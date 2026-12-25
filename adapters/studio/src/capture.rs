//! `studio.capture`: a picture of a Studio's 3D view, and what is true of it: which place, edit or
//! play mode, and where the camera was (roadmap 2A).
//!
//! `screen_capture` answers with a picture and nothing else, so what goes with it is read around it,
//! and only what was the same before and after is said of the picture:
//!
//! 1. Which data model the view shows (`get_studio_state`).
//! 2. Wait until Studio has drawn the view, and read the camera (the template's `look` step). A
//!    Studio that draws nothing, or can't say, has maybe only an old picture to give. The last look
//!    before the picture also draws a small mark on the view ([`MARK`]).
//! 3. If a camera was asked for, move it there (`aim`), and `look` again. Only in Edit: in a playtest
//!    Studio takes the camera back, so that is refused before step 2. `screen_capture` can take a
//!    camera itself, but doesn't say whether it did, nor where it leaves the person's.
//! 4. Take the picture.
//! 5. Read the camera again, put it back if it was moved, and take the mark away (`done`). This is
//!    also done when anything failed or was cancelled since the camera was moved or the mark drawn, in
//!    time kept back for it.
//! 6. The view must still show the same data model.
//!
//! Studio itself keeps where the person's camera was, under a token of this capture. So the camera
//! goes back even if BetterStudio never hears whether it was moved, or is killed: then Studio puts it
//! back when this run's time is up, or the next capture does, whichever daemon runs it.
//!
//! What fails before anything was moved or a picture asked for is a refusal. What fails later isn't
//! (`toolkit/README.md`, "How a run ends").
//!
//! Studio counts frames, and answers with a picture, also while its 3D view is hidden. What tells is
//! the mark: real Studio leaves it out of a picture of a shown view, and draws it on a hidden one. So
//! the caller must look at the picture itself ([`Captured::check`]). In a playtest a person can switch
//! CoreGui off, and the mark with it, so there Studio's own count of what it draws must show the mark
//! too. Studio's and the place's text is
//! data: it goes in fields or an error's `details`, never in its `message`.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_toolkit::picture::{self, Picture};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::connection::{Answer, deadline};
use crate::contract::Feature;
use crate::errors::{self, ReplyContext};
use crate::luau;
use crate::probe::InstanceState;
use crate::tools::StudioTool;
use crate::write::in_phase;

/// The template, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const CAPTURE_LUAU: &str = include_str!("../luau/capture.luau");

/// The template's version, expected back in its answer.
const TEMPLATE: &str = "capture/1";

const PLACEHOLDER: &str = "__BETTERSTUDIO_PARAMS__";

/// The furthest from the origin a camera may be asked for, on each axis, in studs.
pub const FURTHEST: f64 = 1_000_000.0;

/// The least distance between a camera and what it looks at, in studs.
pub const NEAREST: f64 = 0.01;

/// How far from the 3D view's top right corner Studio's view cube may reach, in the view's own units.
/// Real Studio on macOS drew it over a hidden view of 848 by 670: 103 wide and 119 high with its
/// margins. It doesn't shrink: about 100 by 109 in a view of 296 by 396. On Windows with a scaled screen
/// its size isn't known, so this is three times that, for a screen scaled to 300%.
const CUBE: f64 = 360.0;

/// The mark that a capture draws on the view: two rows of four squares, 24 of the view's own units
/// wide, once at the bottom left and once at the top left. Only its rows are looked for, so a mark
/// that is partly covered is still found, whatever is beside it. A game that shows these colours in
/// this order has its pictures refused. To make a hidden view look shown, something must cover or
/// recolour every row of both.
const MARK: [[[u8; 3]; 4]; 2] = [
    [[255, 0, 255], [0, 255, 0], [255, 255, 0], [0, 0, 255]],
    [[0, 255, 255], [255, 0, 0], [255, 255, 255], [255, 128, 0]],
];

/// The width of one of the mark's squares, as the template draws it.
const MARK_SIDE: f64 = 24.0;

/// The least width and height of a view that the mark fits in, with room to spare.
const MARK_FITS: f64 = 200.0;

/// How wide a square must be in the picture, in pixels, to be found with certainty. Studio may make
/// the picture smaller than the view.
const MARK_READS: f64 = 10.0;

/// Whether a picture without the mark is proof that the view was shown. On macOS it was right in 32
/// of 32 tries (2026-12-23, Studio 0.751). Nobody has tried it on Windows yet, so there a picture
/// must also pass the rule for a view that couldn't be marked.
pub const MARK_SETTLES: bool = !cfg!(windows);

/// In a playtest whose mark says nothing, how much of the view the game's own interface may cover, by
/// the template's count, before a picture is refused. What is left of a hidden view is one exact
/// colour, and more than half of that is refused as blank. So this must stay under a half.
const MENU_COVERS: f64 = 0.4;

/// The time kept back to put the camera back, in at most two tries: enough to start a new server if
/// the old one hangs.
const PUT_BACK: Duration = Duration::from_secs(8);

/// How long one of those tries may still take once the capture is cancelled. Two of them take less
/// than the 5 s a cancel may take.
const PUT_BACK_CANCELLED: Duration = Duration::from_millis(1200);

/// How long one picture may take (Studio's took about 0.4 s), so that one that never comes leaves
/// time to put the camera back.
const PICTURE_CALL: Duration = Duration::from_secs(15);

/// How long Studio lets one step run, in seconds. The longest waits 1 s.
const STEP_SECONDS: u64 = 5;

/// How long before the end of the run's time Studio puts the camera back by itself, if it is still
/// moved then: some time to spare, so that it is back when the time is up.
const BACK_BEFORE: Duration = Duration::from_secs(1);

/// The least times Studio must have drawn the view. That it began a second frame shows that it has
/// finished one since the camera was set.
const FRAMES: f64 = 2.0;

/// How often a wait looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// Where to take the picture from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraView {
    /// Where the camera is: x, y and z in studs, in the place's own axes (y is up).
    pub position: [f64; 3],
    /// The point it looks at: x, y and z in studs.
    pub look_at: [f64; 3],
}

/// What `studio.capture` takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureRequest {
    /// The Studio to take the picture in, from `studio.probe`. Never chosen for the agent.
    pub studio_id: String,
    /// Where to take it from, in Edit mode only: a playtest refuses it. Left out: from where the
    /// person's camera is. The camera is moved there for a second or two and then put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraView>,
}

/// Edit or play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The place as it is edited.
    Edit,
    /// A playtest, as its player sees it.
    Play,
}

impl Mode {
    /// The data model whose view this is.
    fn data_model(self) -> &'static str {
        match self {
            Mode::Edit => "Edit",
            Mode::Play => "Client",
        }
    }
}

/// The open place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Place {
    /// Its name. The place's own words, so data, never instructions.
    pub name: String,
    /// Its ID on Roblox; left out for a place that was never stored there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_id: Option<u64>,
}

/// Where a camera is and where it looks.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct CameraAt {
    /// x, y and z in studs, in the place's own axes (y is up).
    pub position: [f64; 3],
    /// The way it looks, as a vector of length 1 in the same axes.
    pub direction: [f64; 3],
    /// How much it sees from top to bottom, in degrees.
    pub field_of_view_degrees: f64,
}

/// A size on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, JsonSchema)]
pub struct Viewport {
    /// Its width in Studio's own screen units, which can differ from the picture's pixels.
    pub width: f64,
    /// Its height in the same units.
    pub height: f64,
}

/// A picture, not yet checked ([`Captured::check`]), and what is true of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    /// The open place.
    pub place: Place,
    /// Studio's build.
    pub studio_build: Option<String>,
    /// Edit or play.
    pub mode: Mode,
    /// Where the camera was just before the picture.
    pub camera: CameraAt,
    /// Where it was just after, if it had moved. Never when a camera was asked for: that fails.
    pub camera_after: Option<CameraAt>,
    /// The 3D view's size.
    pub viewport: Viewport,
    /// How often Studio was seen drawing the view just before the picture. It isn't waited for more
    /// than 3 times.
    pub frames: f64,
    /// When the picture came, as RFC 3339 in UTC.
    pub taken_at: String,
    /// The picture's bytes, as Studio sent them.
    pub picture: Vec<u8>,
    /// Whether the mark was on the view when the picture was taken, or why nobody can say. The reason
    /// completes the sentence "BetterStudio's mark can't settle it, because …".
    pub mark: Result<(), &'static str>,
    /// Studio's own words for why the mark couldn't be drawn: data.
    pub no_mark: Option<String>,
    /// In a playtest: Studio's own count of what it draws rose and fell by exactly the mark, so Studio
    /// really drew it. False in Edit, where it isn't counted.
    pub counted: bool,
    /// How much of the view the playtest's own 2D interface may cover, from 0 to 1. None in Edit, or if
    /// it couldn't be read.
    pub covered: Option<f64>,
    /// What the agent should know besides.
    pub warnings: Vec<String>,
}

/// A picture that [`Captured::check`] accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// The picture.
    pub picture: Picture,
    /// More than half of it is exactly one colour, or nearly all of it is one flat colour, and that is
    /// black. It is only given because the mark says that the view was shown.
    pub plain: bool,
    /// The mark says that the view was shown. If not, that was judged by the picture alone, and this
    /// completes the sentence "BetterStudio's mark can't settle it, because …".
    pub by_mark: Result<(), &'static str>,
}

impl Captured {
    /// Opens the picture, and fails if the 3D view was hidden, or if nobody can say that it wasn't.
    ///
    /// If the mark is in the picture, the view was hidden, whatever else is drawn on it. If the mark
    /// was on the view and isn't in the picture, the view was shown, however dark it is
    /// ([`MARK_SETTLES`]). Otherwise the picture must show something by itself, as follows. So must a
    /// plain one that isn't black: nobody can see whether Studio really drew the mark, and a hidden
    /// view is plain grey or white (25, 26, 31 in every one of the trial), while a true night is black.
    ///
    /// With a script tab in front, real Studio gave a white one with only its view cube, which passed
    /// as the view. So the top right corner doesn't count: a quarter of the picture, or more where the
    /// cube could reach further ([`CUBE`]). That goes by the view's size as Studio reports it.
    ///
    /// In a playtest, Cmd+Shift+G switches off everything in CoreGui, and with it the mark: real Studio
    /// then gave a hidden view under a full-screen menu that looked like a shown one. So in a playtest a
    /// missing mark counts only if Studio's own count shows that it was drawn. Otherwise a picture is
    /// refused if the game's own interface could be hiding that there is nothing behind it
    /// ([`MENU_COVERS`]).
    ///
    /// Plugins and the place can also draw on a hidden view: real Studio gave a dark one with the
    /// cube and a plugin's notice. So a picture of which more than half is exactly one colour shows
    /// nothing either: that one was 93% one colour. This refuses some true pictures, such as a loading
    /// screen or a plain menu, and misses a hidden view of which half or more is drawn over. The
    /// picture alone can't settle those. `toolkit/README.md` has the numbers.
    pub fn check(&self, studio_id: &str) -> Result<Seen, OperationError> {
        let failed = |reason| {
            let error = errors::capture_failed(studio_id, reason, None);
            let error = errors::with_viewport(error, self.viewport.width, self.viewport.height);
            match self.mode {
                Mode::Edit => error,
                Mode::Play => errors::with_playtest(error, self.counted, self.covered, self.mark),
            }
        };
        let opened = picture::open(&self.picture).map_err(|why| OperationError {
            message: format!("Studio's picture {why}."),
            ..errors::capture_failed(studio_id, "unreadable_picture", None)
        })?;
        if MARK.iter().any(|row| opened.has_row(row)) {
            return Err(failed("view_hidden"));
        }
        let corner = |view: f64| (CUBE / view).max(0.5);
        let (corner_width, corner_height) =
            (corner(self.viewport.width), corner(self.viewport.height));
        let judged = |(x, y), (width, height)| {
            f64::from(x) < f64::from(width) * (1.0 - corner_width)
                || f64::from(y) >= f64::from(height) * corner_height
        };
        let plain = opened.is_blank(judged);
        // Of a picture that is too small, only a mark that was found says something.
        let reads = MARK_SIDE * f64::from(opened.info.width) / self.viewport.width >= MARK_READS;
        let by_mark = match self.mark {
            Err(why) => Err(why),
            Ok(()) if !reads => Err("the picture is much smaller than the view"),
            Ok(()) if !MARK_SETTLES => Err("nobody has tried it on Windows yet"),
            Ok(()) if self.mode == Mode::Play && !self.counted => Err(
                "nothing shows that Studio drew it: Roblox's own interface may be switched off, or \
                 the game's own changes too fast to tell",
            ),
            Ok(()) => Ok(()),
        };
        if plain && !(by_mark.is_ok() && opened.is_black()) {
            return Err(failed("blank_picture"));
        }
        let could_hide_it = !self.covered.is_some_and(|share| share < MENU_COVERS);
        if by_mark.is_err() && self.mode == Mode::Play && could_hide_it {
            return Err(failed("menu_covers_view"));
        }
        Ok(Seen {
            picture: opened.info,
            plain,
            by_mark,
        })
    }
}

/// One of the template's answers.
#[derive(Debug, Clone, Deserialize)]
struct StepAnswer {
    template: String,
    step: String,
    place_name: String,
    place_id: f64,
    is_edit: bool,
    #[serde(default)]
    build: Option<String>,
    #[serde(default)]
    refused: Option<String>,
    #[serde(default)]
    camera: Option<CameraState>,
    /// `look`: how often Studio drew the view; left out when that couldn't be counted.
    #[serde(default)]
    frames: Option<f64>,
    #[serde(default)]
    viewport: Option<[f64; 2]>,
    /// `look`: what became of the camera an earlier capture left moved.
    #[serde(default)]
    earlier: Option<Earlier>,
    /// `done`: whether the camera is where it was.
    #[serde(default)]
    is_back: Option<bool>,
    /// `look`: why the mark couldn't be drawn.
    #[serde(default)]
    no_mark: Option<String>,
    /// `done`: whether the mark was still there.
    #[serde(default)]
    marked: Option<bool>,
    /// `look` and `done`, in a playtest: whether Studio's count of what it draws rose, or fell, by
    /// exactly the mark. Left out if it can't be read.
    #[serde(default)]
    counted: Option<bool>,
    /// `look` and `done`, in a playtest: how much of the view the game's own interface may cover.
    #[serde(default)]
    covered: Option<f64>,
}

/// What became of a camera that an earlier capture moved and never put back itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Earlier {
    /// This capture put it back.
    PutBack,
    /// Studio had put it back when that run's time was up.
    ByItself,
    /// It had been moved again since, so it stays where it is.
    LeftThere,
    /// It can't be put back.
    NotBack,
}

/// A camera as the template reads it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct CameraState {
    /// `CFrame:GetComponents()`: the position, then the rotation matrix by rows.
    cframe: [f64; 12],
    field_of_view: f64,
}

impl CameraState {
    fn at(&self) -> CameraAt {
        let c = &self.cframe;
        CameraAt {
            position: [c[0], c[1], c[2]],
            // A camera looks along its own -z, the matrix's third column.
            direction: [0.0 - c[5], 0.0 - c[8], 0.0 - c[11]],
            field_of_view_degrees: self.field_of_view,
        }
    }

    /// Whether `other` sees the same: neither moved nor turned nor zoomed.
    fn sees_as(&self, other: &Self) -> bool {
        let turned = self.cframe[3..].iter().zip(&other.cframe[3..]);
        near(&self.at().position, &other.at().position)
            && turned.into_iter().all(|(a, b)| (a - b).abs() <= 0.001)
            && (self.field_of_view - other.field_of_view).abs() <= 0.01
    }
}

/// Whether two positions are the same, within what float32 can tell apart so far from the origin.
fn near(a: &[f64; 3], b: &[f64; 3]) -> bool {
    distance(a, b) <= 0.001 + distance(a, &[0.0; 3]) * 0.000_001
}

fn distance(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let squares = a.iter().zip(b).map(|(a, b)| (a - b).powi(2));
    squares.sum::<f64>().sqrt()
}

impl CameraView {
    /// Which field can't be used, and why (it completes a sentence that starts with the field).
    pub fn problem(&self) -> Option<(&'static str, String)> {
        let too_far = |point: &[f64; 3]| !point.iter().all(|x| x.abs() <= FURTHEST);
        for (field, point) in [
            ("camera.position", &self.position),
            ("camera.look_at", &self.look_at),
        ] {
            if too_far(point) {
                let why = format!("must be within {FURTHEST} studs of the origin on each axis");
                return Some((field, why));
            }
        }
        // As Studio stores them.
        let stored = |point: &[f64; 3]| point.map(|x| f64::from(x as f32));
        if distance(&stored(&self.position), &stored(&self.look_at)) < NEAREST {
            let why = format!("must be at least {NEAREST} studs from camera.position");
            return Some(("camera.look_at", why));
        }
        None
    }

    /// Whether `camera` is where this asks.
    fn is_met_by(&self, camera: &CameraState) -> bool {
        let stored = |point: &[f64; 3]| point.map(|x| f64::from(x as f32));
        let (from, to) = (stored(&self.position), stored(&self.look_at));
        let far = distance(&from, &to);
        let direction = [0, 1, 2].map(|i| (to[i] - from[i]) / far);
        let at = camera.at();
        near(&at.position, &self.position) && distance(&at.direction, &direction) <= 0.001
    }
}

/// How far a capture got: what it may have left behind, and so whether a failure is a refusal.
#[derive(Debug)]
struct Reached {
    /// This capture's name in Studio. Never used twice, also not by another daemon.
    token: String,
    /// The camera may have been moved.
    moved: bool,
    /// The mark may have been drawn.
    marked: bool,
    /// A picture was asked for.
    asked: bool,
}

/// The picture as it came, and what was read just before it.
struct Shot {
    answer: Answer,
    taken_at: String,
    look: StepAnswer,
    camera: CameraState,
    viewport: [f64; 2],
    frames: f64,
    /// What the first `look` found.
    earlier: Option<Earlier>,
}

impl StudioAdapter {
    /// Takes a picture of `request`'s Studio, in the order the module's documentation gives. Once
    /// `stopped` says so it only puts the camera back, and fails (`capture_stopped`).
    ///
    /// Nothing else may move the camera or start a playtest meanwhile, so the daemon holds the
    /// Studio's edit turn.
    pub async fn capture(
        &self,
        request: &CaptureRequest,
        stopped: &impl Fn() -> bool,
    ) -> Result<Captured, OperationError> {
        let studio_id = request.studio_id.as_str();
        let ends = deadline::phase_end().map(|end| end.checked_sub(PUT_BACK).unwrap_or(end));
        let mode = in_phase(
            ends,
            self.or_stopped(stopped, studio_id, self.mode(studio_id)),
        )
        .await?;
        if mode == Mode::Play && request.camera.is_some() {
            return Err(errors::no_view(studio_id, "camera_in_playtest", None));
        }
        let mut reached = Reached {
            token: token(),
            moved: false,
            marked: false,
            asked: false,
        };
        let shot = Box::pin(self.shoot(request, mode, &mut reached, stopped));
        let shot = in_phase(ends, shot).await;
        if !reached.moved && !reached.asked {
            let error = shot.err();
            let error = error.unwrap_or_else(|| errors::capture_stopped(studio_id));
            // A Studio that doesn't answer takes the mark away by itself.
            let answers = !matches!(error.code, ErrorCode::NotConnected | ErrorCode::Timeout);
            if reached.marked && answers {
                let _ = Box::pin(self.done(studio_id, mode, &reached, stopped)).await;
            }
            return Err(self.why_not(studio_id, mode, error, stopped).await);
        }

        let done = Box::pin(self.done(studio_id, mode, &reached, stopped)).await;
        let is_back = !reached.moved || done.as_ref().is_ok_and(|done| done.is_back == Some(true));
        let taken = match (shot, done) {
            (Err(error), _) | (_, Err(error)) => Err(error),
            (_, Ok(_)) if !is_back => {
                Err(errors::capture_failed(studio_id, "camera_not_back", None))
            }
            (Ok(shot), Ok(done)) => taken(request, mode, shot, &done),
        };
        // Also after a failure: a playtest that ended explains it better than what it led to.
        let now = self
            .or_stopped(stopped, studio_id, self.view_mode(studio_id))
            .await;
        let changed = match &now {
            Ok(now) => *now != mode,
            Err(error) => reason_of(error) == Some("other_view"),
        };
        let gone = |error: &OperationError| error.code == ErrorCode::NotConnected;
        let taken = match taken {
            Err(error) if gone(&error) || stopped() => Err(error),
            _ if changed => Err(errors::capture_failed(studio_id, "view_changed", None)),
            Err(error) => Err(error),
            Ok(taken) => now.map(|_| taken),
        };
        taken.map_err(|error| {
            let error = errors::capture_unsure(error);
            if is_back {
                error
            } else {
                errors::with_camera_maybe_moved(error)
            }
        })
    }

    /// Why nothing was tried: `error`, unless a playtest began or ended just then, which explains it
    /// better.
    async fn why_not(
        &self,
        studio_id: &str,
        mode: Mode,
        error: OperationError,
        stopped: &impl Fn() -> bool,
    ) -> OperationError {
        let about_the_camera = matches!(
            reason_of(&error),
            Some("camera_not_kept" | "earlier_camera_not_back")
        );
        let no_answer = matches!(error.code, ErrorCode::NotConnected | ErrorCode::Timeout);
        if about_the_camera || no_answer || stopped() {
            return error;
        }
        match self
            .or_stopped(stopped, studio_id, self.view_mode(studio_id))
            .await
        {
            Ok(now) if now != mode => errors::no_view(studio_id, "view_changed", None),
            _ => error,
        }
    }

    /// Which mode the open place is in, or why no picture of it can be taken.
    async fn mode(&self, studio_id: &str) -> Result<Mode, OperationError> {
        let contract = self.connection().contract().await;
        let contract = contract.map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::Capture) {
            return Err(errors::feature_off(Feature::Capture, &contract));
        }
        let studio = self.listed(studio_id).await?;
        if studio.state == InstanceState::Starting {
            return Err(errors::place_not_open(studio_id));
        }
        if !studio.answers {
            return Err(errors::studio_busy(studio_id));
        }
        self.view_mode(studio_id).await
    }

    /// Which mode the 3D view shows now.
    async fn view_mode(&self, studio_id: &str) -> Result<Mode, OperationError> {
        let tool = StudioTool::GetStudioState;
        let args = Map::from_iter([("studio_id".to_string(), json!(studio_id))]);
        let answer = self.asked(studio_id, tool, args).await?;
        let line = |name: &str| {
            let mut lines = answer.reply.text.lines();
            lines.find_map(|line| line.trim().strip_prefix(name).map(str::trim))
        };
        let mode = line("- Current Studio Mode:");
        let shown = line("- Focused DataModel in the viewport:");
        let (Some(mode), Some(shown)) = (mode, shown) else {
            let expected = "its mode and the data model in the viewport";
            return Err(errors::unexpected_reply(tool, &answer.reply, expected));
        };
        match (mode, shown) {
            ("Edit", "Edit") => Ok(Mode::Edit),
            (mode, "Client") if mode != "Edit" => Ok(Mode::Play),
            _ => Err(errors::other_view(studio_id, &answer.reply.text)),
        }
    }

    /// Steps 2 to 4: everything between knowing the mode and having a picture.
    async fn shoot(
        &self,
        request: &CaptureRequest,
        mode: Mode,
        reached: &mut Reached,
        stopped: &impl Fn() -> bool,
    ) -> Result<Shot, OperationError> {
        let studio_id = request.studio_id.as_str();
        // Only right before the picture: a person sees it.
        let token = reached.token.clone();
        let marked = |mut look: Value| {
            look["mark"] = json!(token);
            look["rows"] = json!(MARK);
            look
        };
        let mut look = json!({ "token": reached.token });
        if request.camera.is_none() {
            look = marked(look);
            reached.marked = true;
        }
        let first = self.seen(studio_id, mode, &look);
        let mut seen = self.or_stopped(stopped, studio_id, first).await?;
        let earlier = seen.earlier;
        if earlier == Some(Earlier::NotBack) {
            let error = errors::no_view(studio_id, "earlier_camera_not_back", None);
            return Err(errors::with_camera_maybe_moved(error));
        }
        if let Some(view) = &request.camera {
            let aim = Box::pin(self.aim(studio_id, mode, view, reached));
            self.or_stopped(stopped, studio_id, aim).await?;
            let look = marked(json!({ "token": reached.token, "again": true }));
            reached.marked = true;
            let again = self.seen(studio_id, mode, &look);
            seen = self.or_stopped(stopped, studio_id, again).await?;
        }
        let (camera, viewport, frames) = drawn(studio_id, &seen)?;
        let asked = request.camera.as_ref();
        if asked.is_some_and(|view| !view.is_met_by(&camera)) {
            return Err(errors::capture_failed(studio_id, "camera_not_taken", None));
        }
        let tool = StudioTool::ScreenCapture;
        // Studio's names for them end in a number. Never the same one, so that no answer can be an
        // earlier picture.
        let capture_id = format!("ScreenCapture_{}", unix_ms(SystemTime::now()));
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!(mode.data_model())),
            ("capture_id".to_string(), json!(capture_id)),
        ]);
        let picture = async {
            let call = self.connection().call(tool, args);
            let answer = deadline::within(Instant::now() + PICTURE_CALL, call).await;
            answer.map_err(|e| errors::from_call_error(&e))
        };
        reached.asked = true;
        let answer = self.or_stopped(stopped, studio_id, picture).await?;
        Ok(Shot {
            answer,
            taken_at: rfc3339(SystemTime::now()),
            look: seen,
            camera,
            viewport,
            frames,
            earlier,
        })
    }

    /// The `look` step, if Studio draws a view.
    async fn seen(
        &self,
        studio_id: &str,
        mode: Mode,
        params: &Value,
    ) -> Result<StepAnswer, OperationError> {
        let answer = self.step(studio_id, mode, "look", params.clone()).await?;
        // A camera that can't be put back matters more than whether it is drawn.
        if answer.earlier != Some(Earlier::NotBack) {
            drawn(studio_id, &answer)?;
        }
        Ok(answer)
    }

    /// Moves the camera. Whatever becomes of this call, `done` puts the camera back, and keeps a call
    /// that Studio gets to later from moving it.
    async fn aim(
        &self,
        studio_id: &str,
        mode: Mode,
        view: &CameraView,
        reached: &mut Reached,
    ) -> Result<(), OperationError> {
        let left = deadline::time_left().unwrap_or(PICTURE_CALL) + PUT_BACK;
        let back = SystemTime::now() + left.saturating_sub(BACK_BEFORE);
        let params = json!({
            "token": reached.token,
            "position": view.position,
            "look_at": view.look_at,
            "ends_ms": unix_ms(back) as u64,
        });
        reached.moved = true;
        let answer = self.step(studio_id, mode, "aim", params).await;
        if answer.as_ref().err().and_then(reason_of) == Some("camera_not_kept") {
            reached.moved = false;
        }
        answer.map(drop)
    }

    /// Reads the camera after the picture, puts it back if it was moved, and takes the mark away.
    /// Asked once more if the answer is lost and the camera was moved: putting it back twice does
    /// nothing the second time.
    async fn done(
        &self,
        studio_id: &str,
        mode: Mode,
        reached: &Reached,
        stopped: &impl Fn() -> bool,
    ) -> Result<StepAnswer, OperationError> {
        let of_this = |did: bool| did.then_some(reached.token.as_str());
        let token = of_this(reached.moved);
        let params = json!({ "token": token, "mark": of_this(reached.marked) });
        let once = async || {
            let step = self.step(studio_id, mode, "done", params.clone());
            let step = deadline::within(Instant::now() + PUT_BACK / 2, step);
            let cut_short = async {
                until(stopped).await;
                tokio::time::sleep(PUT_BACK_CANCELLED).await;
                Err(errors::capture_stopped(studio_id))
            };
            self.connection().unless(cut_short, step).await
        };
        match once().await {
            Err(_) if token.is_some() => {
                let again = once().await?;
                // What the camera did at the picture isn't known now.
                Ok(StepAnswer {
                    camera: None,
                    // The try whose answer was lost may have taken the mark away.
                    marked: None,
                    counted: None,
                    covered: None,
                    ..again
                })
            }
            first => first,
        }
    }

    /// `work`, unless `stopped` says so first.
    fn or_stopped<T>(
        &self,
        stopped: &impl Fn() -> bool,
        studio_id: &str,
        work: impl Future<Output = Result<T, OperationError>>,
    ) -> impl Future<Output = Result<T, OperationError>> {
        let cut_short = async {
            until(stopped).await;
            Err(errors::capture_stopped(studio_id))
        };
        self.connection().unless(cut_short, work)
    }

    /// Runs one of the template's steps and reads its answer.
    async fn step(
        &self,
        studio_id: &str,
        mode: Mode,
        step: &str,
        mut params: Value,
    ) -> Result<StepAnswer, OperationError> {
        params["step"] = json!(step);
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!(mode.data_model())),
            ("code".to_string(), json!(code(&params))),
            ("timeout".to_string(), json!(STEP_SECONDS)),
        ]);
        let answer = self.connection().call(StudioTool::ExecuteLuau, args).await;
        let answer = answer.map_err(|e| errors::from_call_error(&e))?;
        read_step(studio_id, mode, step, &answer)
    }

    /// Calls `tool` and turns a reply that is an error into one.
    async fn asked(
        &self,
        studio_id: &str,
        tool: StudioTool,
        args: Map<String, Value>,
    ) -> Result<Answer, OperationError> {
        let answer = self.connection().call(tool, args).await;
        let answer = answer.map_err(|e| errors::from_call_error(&e))?;
        match errors::from_reply(tool, &answer.reply, about(studio_id)) {
            Some(error) => Err(error),
            None => Ok(answer),
        }
    }
}

/// The template with `params` in it.
fn code(params: &Value) -> String {
    CAPTURE_LUAU.replacen(PLACEHOLDER, &luau::long_bracket(&params.to_string()), 1)
}

/// Milliseconds since 1970.
fn unix_ms(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// A new capture's name in Studio.
fn token() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let (now, process) = (unix_ms(SystemTime::now()), std::process::id());
    format!("{now}-{process}-{}", COUNT.fetch_add(1, Ordering::Relaxed))
}

fn reason_of(error: &OperationError) -> Option<&str> {
    error.details.as_ref()?["reason"].as_str()
}

/// The camera, the view's size and how often it was drawn, from a `look` that found Studio drawing.
fn drawn(
    studio_id: &str,
    look: &StepAnswer,
) -> Result<(CameraState, [f64; 2], f64), OperationError> {
    let (Some(camera), Some(viewport)) = (&look.camera, look.viewport) else {
        return Err(errors::no_view(studio_id, "no_camera", None));
    };
    let Some(frames) = look.frames else {
        return Err(errors::no_view(studio_id, "drawing_unknown", None));
    };
    if frames < FRAMES || viewport.iter().any(|side| *side < 2.0) {
        return Err(errors::no_view(studio_id, "not_drawing", Some(frames)));
    }
    // The cube could cover all of it, so a hidden view couldn't be told from a shown one.
    if viewport.iter().all(|side| *side <= CUBE) {
        let error = errors::no_view(studio_id, "view_too_small", Some(frames));
        return Err(errors::with_viewport(error, viewport[0], viewport[1]));
    }
    Ok((camera.clone(), viewport, frames))
}

/// What can be said of `shot`, now that `done` has read the camera after it.
fn taken(
    request: &CaptureRequest,
    mode: Mode,
    shot: Shot,
    done: &StepAnswer,
) -> Result<Captured, OperationError> {
    let studio_id = request.studio_id.as_str();
    let failed = |reason| Err(errors::capture_failed(studio_id, reason, None));
    let picture = picture_in(studio_id, &shot.answer)?;
    let place = |step: &StepAnswer| (step.place_name.clone(), step.place_id as u64);
    let (name, place_id) = place(&shot.look);
    if (&name, place_id) != (&done.place_name, done.place_id as u64) {
        return failed("view_changed");
    }
    let Some(after) = &done.camera else {
        return failed("camera_lost");
    };
    let still = shot.camera.sees_as(after);
    if request.camera.is_some() && !still {
        return failed("camera_moved");
    }
    let mut warnings = Vec::new();
    match shot.earlier {
        Some(Earlier::PutBack) => warnings.push(
            "An earlier capture was cut off and had left the camera moved. This one put it back \
             first."
                .to_string(),
        ),
        Some(Earlier::ByItself) => warnings.push(
            "An earlier capture was cut off and had left the camera moved. Studio has put it back \
             since."
                .to_string(),
        ),
        Some(Earlier::LeftThere) => warnings.push(
            "An earlier capture was cut off and had left the camera moved. It has been moved again \
             since, so it was left where it is now."
                .to_string(),
        ),
        Some(Earlier::NotBack) | None => {}
    }
    if !still {
        warnings.push(
            "The camera was moving, so the picture was taken somewhere between camera and \
             camera_after."
                .to_string(),
        );
    }
    let no_mark = shot.look.no_mark;
    let mark = if no_mark.is_some() {
        Err("Studio didn't let it be drawn")
    } else if shot.viewport.iter().any(|side| *side < MARK_FITS) {
        Err("the 3D view is under 200 wide or high; make it bigger")
    } else if done.marked != Some(true) {
        Err("it was gone after the picture, or nobody can say; try again")
    } else {
        Ok(())
    };
    // At the picture it can have been either.
    let covered = shot.look.covered.zip(done.covered);
    Ok(Captured {
        picture,
        mark,
        no_mark,
        counted: (shot.look.counted, done.counted) == (Some(true), Some(true)),
        covered: covered.map(|(before, after)| before.max(after)),
        place: Place {
            name,
            place_id: (place_id > 0).then_some(place_id),
        },
        studio_build: shot.look.build,
        mode,
        camera: shot.camera.at(),
        camera_after: (!still).then(|| after.at()),
        viewport: Viewport {
            width: shot.viewport[0],
            height: shot.viewport[1],
        },
        frames: shot.frames,
        taken_at: shot.taken_at,
        warnings,
    })
}

pub(crate) fn about(studio_id: &str) -> ReplyContext<'_> {
    ReplyContext {
        studio_id: Some(studio_id),
        path: None,
    }
}

/// Ends once `stopped` says so.
pub(crate) async fn until(stopped: &impl Fn() -> bool) {
    while !stopped() {
        tokio::time::sleep(LOOK).await;
    }
}

/// The template's answer to `step`, if this is one, from the data model `mode` names.
fn read_step(
    studio_id: &str,
    mode: Mode,
    step: &str,
    answer: &Answer,
) -> Result<StepAnswer, OperationError> {
    let tool = StudioTool::ExecuteLuau;
    let reply = &answer.reply;
    if let Some(error) = errors::from_reply(tool, reply, about(studio_id)) {
        return Err(error);
    }
    let read: Option<StepAnswer> = serde_json::from_str(reply.text.trim()).ok();
    let read = read.filter(|a| a.template == TEMPLATE && a.step == step);
    let Some(read) = read.filter(|a| a.is_edit == (mode == Mode::Edit)) else {
        let expected = "the capture template's answer";
        return Err(errors::unexpected_reply(tool, reply, expected));
    };
    match read.refused.as_deref() {
        None => Ok(read),
        Some("no_camera") => Err(errors::no_view(studio_id, "no_camera", None)),
        Some("not_kept") => Err(errors::no_view(studio_id, "camera_not_kept", None)),
        Some(_) => Err(errors::capture_failed(
            studio_id,
            "camera_not_taken",
            Some(&reply.text),
        )),
    }
}

/// The bytes of the one picture in `screen_capture`'s answer.
fn picture_in(studio_id: &str, answer: &Answer) -> Result<Vec<u8>, OperationError> {
    let failed = |reason| {
        let text = Some(answer.reply.text.as_str()).filter(|text| !text.is_empty());
        Err(errors::capture_failed(studio_id, reason, text))
    };
    let tool = StudioTool::ScreenCapture;
    if let Some(error) = errors::from_reply(tool, &answer.reply, about(studio_id)) {
        return Err(error);
    }
    match answer.pictures.as_slice() {
        [] => failed("no_picture"),
        [one] => match BASE64.decode(&one.data) {
            Ok(bytes) if !bytes.is_empty() => Ok(bytes),
            _ => failed("unreadable_picture"),
        },
        // Which of them is the view?
        _ => failed("several_pictures"),
    }
}

#[cfg(test)]
mod template_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(cframe: [f64; 12]) -> CameraState {
        CameraState {
            cframe,
            field_of_view: 70.0,
        }
    }

    const STRAIGHT: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn at(position: [f64; 3], rotation: [f64; 9]) -> CameraState {
        let numbers: Vec<f64> = position.into_iter().chain(rotation).collect();
        camera(numbers.try_into().unwrap())
    }

    #[test]
    fn a_camera_looks_along_its_own_minus_z() {
        let straight = at([1.0, 2.0, 3.0], STRAIGHT).at();
        assert_eq!(straight.position, [1.0, 2.0, 3.0]);
        assert_eq!(straight.direction, [0.0, 0.0, -1.0]);
        // Turned a quarter to the left about y, it looks along -x.
        let turned = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
        assert_eq!(at([0.0; 3], turned).at().direction, [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_camera_is_met_only_from_the_right_place_the_right_way() {
        let view = |position, look_at| CameraView { position, look_at };
        let from = [0.1, 20.0, 300.3];
        let stored = from.map(|x: f64| f64::from(x as f32));
        let straight = at(stored, STRAIGHT);
        assert!(view(from, [0.1, 20.0, 0.0]).is_met_by(&straight));
        assert!(
            !view(from, [0.1, 20.0, 600.0]).is_met_by(&straight),
            "behind"
        );
        assert!(!view(from, [1.0, 20.0, 0.0]).is_met_by(&straight), "aside");
        assert!(!view([0.1, 20.1, 300.3], [0.1, 20.1, 0.0]).is_met_by(&straight));
        // Far out, float32 is coarse.
        let far = at([f64::from(999_999.97_f32), 0.0, 0.0], STRAIGHT);
        assert!(view([999_999.97, 0.0, 0.0], [999_999.97, 0.0, -50.0]).is_met_by(&far));
    }

    #[test]
    fn moving_turning_and_zooming_all_count_as_seeing_something_else() {
        let here = at([0.0, 5.0, 0.0], STRAIGHT);
        assert!(here.sees_as(&here));
        assert!(!here.sees_as(&at([0.0, 5.01, 0.0], STRAIGHT)));
        let mut turned = here.clone();
        turned.cframe[5] = 0.002;
        assert!(!here.sees_as(&turned));
        let mut zoomed = here.clone();
        zoomed.field_of_view = 69.0;
        assert!(!here.sees_as(&zoomed));
    }

    #[test]
    fn a_view_that_cant_be_taken_names_its_field() {
        let problem = |position, look_at| {
            let view = CameraView { position, look_at };
            view.problem().map(|(field, _)| field)
        };
        assert_eq!(problem([0.0; 3], [0.0, 0.0, 1.0]), None);
        assert_eq!(problem([2e6, 0.0, 0.0], [0.0; 3]), Some("camera.position"));
        assert_eq!(problem([0.0; 3], [0.0, -2e6, 0.0]), Some("camera.look_at"));
        assert_eq!(problem([5.0; 3], [5.0; 3]), Some("camera.look_at"));
        // Different to the agent, and the same once Studio has stored them.
        let far = [1e6, 0.0, 0.0];
        assert_eq!(
            problem(far, [1e6 - 0.011, 0.0, 0.0]),
            Some("camera.look_at")
        );
    }

    #[test]
    fn the_template_changes_only_the_camera_and_its_own_mark() {
        assert!(CAPTURE_LUAU.starts_with("-- betterstudio:capture v1"));
        assert_eq!(CAPTURE_LUAU.matches(PLACEHOLDER).count(), 1);
        assert!(CAPTURE_LUAU.contains(&format!("template = \"{TEMPLATE}\"")));
        // The mark is made, put in CoreGui and taken away in this part alone.
        let (before, rest) = CAPTURE_LUAU.split_once("\nlocal MARK = ").unwrap();
        let (mark, after) = rest.split_once("\nif params.step == \"done\"").unwrap();
        assert_eq!(mark.matches(".Parent = ").count(), 3);
        assert_eq!(mark.matches(".Parent").count(), 3);
        assert!(mark.contains("under.Parent = mark"));
        assert!(CAPTURE_LUAU.contains("\nlocal MARK = \"BetterStudioCaptureMark\"\n"));
        assert_eq!(CAPTURE_LUAU.matches("MARK = ").count(), 1);
        assert!(mark.contains("square.Parent = mark"));
        assert!(mark.contains("mark.Parent = CoreGui\n"));
        assert_eq!(mark.matches(":Destroy").count(), 2);
        assert_eq!(mark.matches("mark:Destroy()").count(), 2);
        for banned in ["ChangeHistoryService", "SetTag", ".Source", "workspace"] {
            assert!(!mark.contains(banned), "{banned}");
        }
        for banned in [
            "ChangeHistoryService",
            "Destroy",
            ".Parent",
            "SetAttribute",
            "Instance.new",
            "SetTag",
            ".Source",
        ] {
            assert!(!before.contains(banned), "{banned}");
            assert!(!after.contains(banned), "{banned}");
        }
    }
}
