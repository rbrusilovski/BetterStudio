//! `studio.capture`: a picture of a Studio's 3D view, and what is true of it: which place, edit or
//! play mode, and where the camera was (roadmap 2A).
//!
//! `screen_capture` answers with a picture and nothing else, so what goes with it is read around it,
//! and only what was the same before and after is said of the picture:
//!
//! 1. Which data model the view shows (`get_studio_state`).
//! 2. If a camera was asked for, move it there (the template's `aim` step). `screen_capture` can take
//!    a camera itself, but doesn't say whether it did, nor where it leaves the person's.
//! 3. Wait until Studio has drawn the view, and read the camera (`look`). A Studio that draws nothing
//!    has only an old picture to give.
//! 4. Take the picture.
//! 5. Read the camera again, and put it back if it was moved (`done`). This is also done when
//!    anything after step 2 failed or was cancelled, in time kept back for it.
//! 6. The view must still show the same data model.
//!
//! Whether the picture shows anything is the caller's to check. Studio's and the place's text is
//! data: it goes in fields or an error's `details`, never in its `message`.

use std::future::Future;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{ErrorCode, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::connection::{Answer, CallError, deadline};
use crate::contract::Feature;
use crate::errors::{self, ReplyContext};
use crate::luau;
use crate::probe::InstanceState;
use crate::tools::StudioTool;
use crate::write::{in_phase, maybe_sent};

/// The template, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const CAPTURE_LUAU: &str = include_str!("../luau/capture.luau");

/// The template's version, expected back in its answer.
const TEMPLATE: &str = "capture/1";

const PLACEHOLDER: &str = "__BETTERSTUDIO_PARAMS__";

/// The furthest from the origin a camera may be asked for, on each axis, in studs.
pub const FURTHEST: f64 = 1_000_000.0;

/// The least distance between a camera and what it looks at, in studs.
pub const NEAREST: f64 = 0.01;

/// The time kept back to put the camera back: enough to start a new server if the old one hangs.
const PUT_BACK: Duration = Duration::from_secs(8);

/// Once cancelled, how long a call that is moving the camera may still take to say where it was, and
/// then how long putting it back may take. Together less than the 5 s a cancel may take.
const AIM_GRACE: Duration = Duration::from_millis(1500);
const PUT_BACK_CANCELLED: Duration = Duration::from_millis(2500);

/// How long one picture may take (Studio's took about 0.4 s), so that one that never comes leaves
/// time to put the camera back.
const PICTURE_CALL: Duration = Duration::from_secs(15);

/// How long Studio lets one step run, in seconds. The longest waits 1 s.
const STEP_SECONDS: u64 = 5;

/// When Studio puts the camera back by itself, in seconds after it was moved, if nobody else has.
/// Longer than any capture.
const HOLD_SECONDS: u64 = 60;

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
    /// Where to take it from. Left out: from where the person's camera is. The camera is moved there
    /// for about a second and then put back.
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

/// A picture, not yet checked, and what is true of it.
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
    /// When the picture came, as RFC 3339 in UTC.
    pub taken_at: String,
    /// The picture's bytes, as Studio sent them.
    pub picture: Vec<u8>,
    /// What the agent should know besides.
    pub warnings: Vec<String>,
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
    /// `aim`: the camera before it was moved.
    #[serde(default)]
    was: Option<CameraState>,
    /// `look`: how often Studio drew the view; left out when that couldn't be counted.
    #[serde(default)]
    frames: Option<f64>,
    #[serde(default)]
    viewport: Option<[f64; 2]>,
    /// `done`: whether the camera is where it was.
    #[serde(default)]
    is_back: Option<bool>,
}

/// A camera as the template reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CameraState {
    /// `CFrame:GetComponents()`: the position, then the rotation matrix by rows.
    cframe: [f64; 12],
    focus: [f64; 12],
    camera_type: String,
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

/// What became of the person's camera.
enum Moved {
    /// Nothing moved it.
    No,
    /// It was moved from `was` to `to`.
    To {
        was: Box<CameraState>,
        to: Box<CameraState>,
    },
    /// A call that moves it was sent, and its answer never came.
    Unknown,
}

/// The picture as it came, and what was read just before it.
struct Shot {
    answer: Answer,
    taken_at: String,
    look: StepAnswer,
    camera: CameraState,
    viewport: [f64; 2],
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
        let mut moved = Moved::No;
        let mode = in_phase(ends, or_stopped(stopped, studio_id, self.mode(studio_id))).await?;
        let shot = Box::pin(self.shoot(request, mode, &mut moved, stopped));
        let shot = in_phase(ends, shot).await;

        let (was, to) = match moved {
            Moved::Unknown => {
                // It fails: `shoot` gives no picture without that answer.
                let error = shot.err();
                let error = error.unwrap_or_else(|| errors::capture_stopped(studio_id));
                return Err(errors::with_camera_maybe_moved(error));
            }
            Moved::No if shot.is_err() => return Err(shot.err().expect("just looked")),
            Moved::No => (None, None),
            Moved::To { was, to } => (Some(was), Some(to)),
        };
        let budget = if stopped() {
            PUT_BACK_CANCELLED
        } else {
            PUT_BACK
        };
        let done = Box::pin(self.done(studio_id, mode, was.as_deref(), to.as_deref()));
        let done = deadline::within(Instant::now() + budget, done).await;
        let left = |error| match was {
            Some(_) => errors::with_camera_maybe_moved(error),
            None => error,
        };
        let shot = match (&done, shot) {
            (Ok(done), Err(error)) if done.is_back == Some(true) => return Err(error),
            (_, Err(error)) => return Err(left(error)),
            (_, Ok(shot)) => shot,
        };
        let done = done.map_err(|error| left(errors::capture_unsure(error)))?;
        if was.is_some() && done.is_back != Some(true) {
            let error = errors::capture_failed(studio_id, "camera_not_back", None);
            return Err(left(error));
        }
        let after = done.camera.as_ref();
        let after = after.ok_or_else(|| errors::capture_failed(studio_id, "no_camera", None))?;

        let now = or_stopped(stopped, studio_id, self.view_mode(studio_id)).await;
        let same_place = (&shot.look.place_name, shot.look.place_id as u64)
            == (&done.place_name, done.place_id as u64);
        if now.map_err(errors::capture_unsure)? != mode || !same_place {
            return Err(errors::capture_failed(studio_id, "view_changed", None));
        }
        let still = shot.camera.sees_as(after);
        if request.camera.is_some() && !still {
            return Err(errors::capture_failed(studio_id, "camera_moved", None));
        }

        let mut warnings = Vec::new();
        if !still {
            warnings.push(
                "The camera was moving, so the picture was taken somewhere between camera and \
                 camera_after."
                    .to_string(),
            );
        }
        if shot.look.frames.is_none() {
            warnings.push(
                "Studio didn't let BetterStudio check that it is drawing its 3D view, so the \
                 picture may be older than taken_at."
                    .to_string(),
            );
        }
        let place_id = shot.look.place_id as u64;
        Ok(Captured {
            picture: picture_in(studio_id, &shot.answer)?,
            place: Place {
                name: shot.look.place_name,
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
            taken_at: shot.taken_at,
            warnings,
        })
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
        moved: &mut Moved,
        stopped: &impl Fn() -> bool,
    ) -> Result<Shot, OperationError> {
        let studio_id = request.studio_id.as_str();
        if let Some(view) = &request.camera {
            self.aim(studio_id, mode, view, moved, stopped).await?;
        }
        let look = self.step(studio_id, mode, "look", json!({}));
        let look = or_stopped(stopped, studio_id, look).await?;
        let (Some(camera), Some(viewport)) = (look.camera.clone(), look.viewport) else {
            return Err(errors::no_view(studio_id, "no_camera"));
        };
        if look.frames == Some(0.0) || viewport.iter().any(|side| *side < 2.0) {
            return Err(errors::no_view(studio_id, "not_drawing"));
        }
        if request
            .camera
            .as_ref()
            .is_some_and(|v| !v.is_met_by(&camera))
        {
            return Err(errors::capture_failed(studio_id, "camera_not_taken", None));
        }
        let tool = StudioTool::ScreenCapture;
        // Studio's names for them end in a number. Never the same one, so that no answer can be an
        // earlier picture.
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let capture_id = format!("ScreenCapture_{}", now.unwrap_or_default().as_millis());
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
        let answer = or_stopped(stopped, studio_id, picture).await?;
        Ok(Shot {
            answer,
            taken_at: rfc3339(SystemTime::now()),
            look,
            camera,
            viewport,
        })
    }

    /// Moves the camera, and notes in `moved` where it was. Even when stopped it waits a moment for
    /// that: only then can the camera be put back.
    async fn aim(
        &self,
        studio_id: &str,
        mode: Mode,
        view: &CameraView,
        moved: &mut Moved,
        stopped: &impl Fn() -> bool,
    ) -> Result<(), OperationError> {
        let params = json!({
            "position": view.position,
            "look_at": view.look_at,
            "hold_seconds": HOLD_SECONDS,
        });
        if stopped() {
            return Err(errors::capture_stopped(studio_id));
        }
        let mut call = Box::pin(self.call_step(studio_id, mode, "aim", params));
        let answer = tokio::select! {
            biased;
            answer = &mut call => Some(answer),
            () = until(stopped) => tokio::time::timeout(AIM_GRACE, &mut call).await.ok(),
        };
        let answer = match answer {
            Some(Ok(answer)) => answer,
            Some(Err(error)) => {
                if maybe_sent(StudioTool::ExecuteLuau, &error) {
                    *moved = Moved::Unknown;
                }
                return Err(errors::from_call_error(&error));
            }
            None => {
                *moved = Moved::Unknown;
                return Err(errors::capture_stopped(studio_id));
            }
        };
        let answer = read_step(studio_id, mode, "aim", &answer).inspect_err(|error| {
            // Studio has no such place any more, or the place no camera: nothing was moved.
            let nothing_there = error.code == ErrorCode::NotConnected
                || error
                    .details
                    .as_ref()
                    .is_some_and(|d| d["reason"] == "no_camera");
            if !nothing_there {
                *moved = Moved::Unknown;
            }
        })?;
        let (Some(was), Some(to)) = (answer.was, answer.camera) else {
            *moved = Moved::Unknown;
            return Err(errors::capture_failed(studio_id, "camera_not_taken", None));
        };
        *moved = Moved::To {
            was: Box::new(was),
            to: Box::new(to),
        };
        Ok(())
    }

    /// Reads the camera after the picture, and puts it back to `was`. Asked once more if the answer
    /// is lost, and then the camera is put back only if it is still where it was moved `to`: the
    /// first may have done it, and the person moved it since.
    async fn done(
        &self,
        studio_id: &str,
        mode: Mode,
        was: Option<&CameraState>,
        to: Option<&CameraState>,
    ) -> Result<StepAnswer, OperationError> {
        let tries = Instant::now() + deadline::time_left().unwrap_or(PUT_BACK) / 2;
        let first = self.step(studio_id, mode, "done", json!({ "was": was }));
        let first = deadline::within(tries, first).await;
        let (Err(_), Some(was), Some(to)) = (&first, was, to) else {
            return first;
        };
        let params = json!({ "was": was, "only_if_at": to.cframe });
        let second = self.step(studio_id, mode, "done", params).await?;
        // Nothing to put back any more, so it is where the first try or the person put it.
        let is_back = second.is_back.or_else(|| {
            let camera = second.camera.as_ref()?;
            Some(!camera.sees_as(to))
        });
        // What the camera did at the picture isn't known now.
        Ok(StepAnswer {
            is_back,
            camera: None,
            ..second
        })
    }

    /// Runs one of the template's steps and reads its answer.
    async fn step(
        &self,
        studio_id: &str,
        mode: Mode,
        step: &str,
        params: Value,
    ) -> Result<StepAnswer, OperationError> {
        let answer = self.call_step(studio_id, mode, step, params).await;
        let answer = answer.map_err(|e| errors::from_call_error(&e))?;
        read_step(studio_id, mode, step, &answer)
    }

    async fn call_step(
        &self,
        studio_id: &str,
        mode: Mode,
        step: &str,
        mut params: Value,
    ) -> Result<Answer, CallError> {
        params["step"] = json!(step);
        let params = luau::long_bracket(&params.to_string());
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!(mode.data_model())),
            (
                "code".to_string(),
                json!(CAPTURE_LUAU.replacen(PLACEHOLDER, &params, 1)),
            ),
            ("timeout".to_string(), json!(STEP_SECONDS)),
        ]);
        self.connection().call(StudioTool::ExecuteLuau, args).await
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

/// `work`, unless `stopped` says so first. On the heap: a capture is many calls deep, more than a
/// thread's stack holds in a debug build.
async fn or_stopped<T>(
    stopped: &impl Fn() -> bool,
    studio_id: &str,
    work: impl Future<Output = Result<T, OperationError>>,
) -> Result<T, OperationError> {
    let mut work = Box::pin(work);
    tokio::select! {
        biased;
        () = until(stopped) => Err(errors::capture_stopped(studio_id)),
        done = &mut work => done,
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
        Some("no_camera") => Err(errors::no_view(studio_id, "no_camera")),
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
        return Err(errors::capture_unsure(error));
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
mod tests {
    use super::*;

    fn camera(cframe: [f64; 12]) -> CameraState {
        CameraState {
            cframe,
            focus: [0.0; 12],
            camera_type: "Fixed".into(),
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
    fn the_template_changes_only_the_camera() {
        assert!(CAPTURE_LUAU.starts_with("-- betterstudio:capture v1"));
        assert_eq!(CAPTURE_LUAU.matches(PLACEHOLDER).count(), 1);
        assert!(CAPTURE_LUAU.contains(&format!("template = \"{TEMPLATE}\"")));
        for banned in [
            "ChangeHistoryService",
            "Destroy",
            ".Parent",
            "SetAttribute",
            "Instance.new",
            ".Source",
        ] {
            assert!(!CAPTURE_LUAU.contains(banned), "{banned}");
        }
    }
}
