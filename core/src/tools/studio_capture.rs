//! `studio.capture`: takes a picture of the open place in Studio, checks that it shows something,
//! and saves it in the project's `.betterstudio/answers/`. The Studio side is
//! `betterstudio_adapter_studio::capture`.

use betterstudio_adapter_studio::capture::{
    CameraAt, CaptureRequest, Captured, Mode, Place, Viewport,
};
use betterstudio_adapter_studio::errors;
use betterstudio_protocol::{DurationClass, OperationError};
use schemars::JsonSchema;
use serde::Serialize;

use super::{STUDIO, STUDIO_ID_BYTES, SavedFile, Tool, ToolInfo, ToolRun, bad_value, check_text};

/// How much the picture's shape may differ from the 3D view's before the answer says so.
const SAME_SHAPE: f64 = 0.05;

/// The tool.
#[derive(Debug, Clone, Copy)]
pub struct StudioCapture;

/// What `studio.capture` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CaptureAnswer {
    /// The picture. It was opened, and as far as BetterStudio can tell the view was in front. What it
    /// shows is for whoever looks at it.
    pub picture: SavedPicture,
    /// The Studio it was taken in.
    pub studio_id: String,
    /// Studio's build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_build: Option<String>,
    /// The open place.
    pub place: Place,
    /// `edit`, or `play` for a playtest, as its player sees it.
    pub mode: Mode,
    /// The camera the picture was taken from.
    pub camera: CameraAt,
    /// Where the camera was just after the picture, if it was moving: the picture is from somewhere
    /// between the two. Never there when a camera was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera_after: Option<CameraAt>,
    /// The size of Studio's 3D view.
    pub viewport: Viewport,
    /// When the picture was taken, as RFC 3339 in UTC, by this computer's clock.
    pub taken_at: String,
}

/// A saved picture.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SavedPicture {
    /// The file.
    pub file: SavedFile,
    /// `jpeg` or `png`.
    pub format: String,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

impl Tool for StudioCapture {
    type Input = CaptureRequest;
    type Output = CaptureAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "studio.capture",
            version: 1,
            description: "Takes a picture of the 3D view of the place open in Studio, in Edit mode \
                          or in a playtest, and saves it in the project. Says which place it shows, \
                          the mode, and where the camera was and looked. With a camera, which only \
                          works in Edit mode, takes it from there: the person's camera moves for a \
                          second or two and is put back. In a playtest a camera is refused before \
                          anything moves; leave it out for the player's view. Right before each \
                          picture BetterStudio draws two small coloured marks on the view, and takes \
                          them away right after: the person sees them flash for about a second. Studio \
                          leaves them out of a picture of a shown view and draws them on a hidden \
                          one, so a hidden view is refused, and a black night is given with a warning. \
                          Any other picture that is one flat colour, or most of which is exactly \
                          one, is refused too, also a true one of a plain menu or loading screen. \
                          Where a mark can't settle it (on Windows, where this is unproven, in a \
                          very narrow view, or if it couldn't be drawn), black is refused as well, \
                          and a hidden view with much drawn on it can pass; a warning says so. In a \
                          playtest with Roblox's own interface switched off (Cmd+Shift+G) a large \
                          menu is refused. Also \
                          fails if the picture can't be opened, if the camera isn't where it \
                          was asked to be, or if Studio isn't seen drawing the view. It can't tell \
                          what the picture shows: look at it. A board, name tag or sign with \
                          AlwaysOnTop (a BillboardGui or SurfaceGui) was missing from the picture \
                          of a playtest on a Mac although it was on screen, and no warning says so; \
                          nobody has tried it in Edit mode or on Windows. That the picture \
                          is new is judged only by \
                          counting the frames Studio draws, which it also does while the view is \
                          hidden, and in a playtest the game's own scripts can change the view.",
            duration: DurationClass::Seconds,
            cost: "Two execute_luau calls, or four with a camera, and one more if an answer is \
                   lost; they empty that Studio's Redo. Waits its turn behind the live edits, test runs and other captures \
                   there, at most a third of its time.",
            needs: &[(
                STUDIO,
                "Roblox Studio with the place open and its MCP server on, to take the picture in.",
            )],
            changes: &[
                (
                    "undo_waypoints",
                    "Whatever the person could still Redo in Studio is lost. The undo history may \
                     get an \"Assistant\" step that changes nothing: on a Mac there was none, or \
                     one for a whole series of calls. On Windows nobody has counted.",
                ),
                (
                    "camera_moved",
                    "With a camera, the person's view is elsewhere for a second or two. If \
                     BetterStudio is killed meanwhile, Studio puts it back by the end of the time \
                     limit, or the next capture does.",
                ),
                (
                    "saved_pictures",
                    "The picture is saved as a file in the project's .betterstudio/answers/. Nothing \
                     removes old ones.",
                ),
            ],
            time_seconds: 60,
            file_bytes: None,
        }
    }

    fn check(&self, input: &CaptureRequest) -> Result<(), OperationError> {
        check_text("studio_id", &input.studio_id, STUDIO_ID_BYTES)?;
        match input.camera.as_ref().and_then(|camera| camera.problem()) {
            Some((field, problem)) => Err(bad_value(field, &problem)),
            None => Ok(()),
        }
    }

    fn run(
        &self,
        run: &ToolRun<'_>,
        input: CaptureRequest,
    ) -> Result<CaptureAnswer, OperationError> {
        let taken = take(run, &input);
        let captured = taken.map_err(|error| ended(run, error))?;
        for warning in &captured.warnings {
            run.warn(warning);
        }
        let studio_id = input.studio_id;
        let seen = captured.check(&studio_id)?;
        if let Err(why) = seen.by_mark {
            run.warn(&format!(
                "Whether the 3D view was in front was judged by the picture alone. BetterStudio's \
                 mark can't settle it, because {why}. Look at the picture with care."
            ));
        }
        if seen.plain {
            run.warn(
                "More than half of the picture is black. The 3D view was in front, as far as \
                 BetterStudio's mark can tell, so it can be a dark place or a night sky.",
            );
        }
        let shape = |width: f64, height: f64| width / height;
        let view = shape(captured.viewport.width, captured.viewport.height);
        let picture = shape(seen.picture.width.into(), seen.picture.height.into());
        if (picture / view - 1.0).abs() > SAME_SHAPE {
            run.warn(
                "The picture's shape isn't the 3D view's, so it may show more or less than the view.",
            );
        }
        let extension = if seen.picture.format == "jpeg" {
            "jpg"
        } else {
            "png"
        };
        let file = run.save(extension, &captured.picture)?;
        Ok(CaptureAnswer {
            picture: SavedPicture {
                file,
                format: seen.picture.format.to_string(),
                width: seen.picture.width,
                height: seen.picture.height,
            },
            studio_id,
            studio_build: captured.studio_build,
            place: captured.place,
            mode: captured.mode,
            camera: captured.camera,
            camera_after: captured.camera_after,
            viewport: captured.viewport,
            taken_at: captured.taken_at,
        })
    }
}

/// Takes the picture, in the Studio's turn: an edit, a test run or another capture there would move
/// the camera or change what it sees.
fn take(run: &ToolRun<'_>, input: &CaptureRequest) -> Result<Captured, OperationError> {
    let ctx = run.ctx();
    let turn = ctx.edit_turn(&input.studio_id)?;
    if let Some(waited) = turn.warning() {
        run.warn(&waited.message);
    }
    let host = ctx.daemon().studio();
    let stopped = || run.check_time().is_err();
    host.run(host.adapter().capture(input, &stopped))?
}

/// `error`, or the run's own end if that is what stopped it. That the camera may not be back is said
/// either way.
fn ended(run: &ToolRun<'_>, error: OperationError) -> OperationError {
    let Err(end) = run.check_time() else {
        return error;
    };
    let details = error.details.as_ref();
    if details.is_some_and(|details| details["camera"] == "maybe_moved") {
        return errors::with_camera_maybe_moved(end);
    }
    end
}
