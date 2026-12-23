//! `studio.capture`: takes a picture of the open place in Studio, checks that it shows something,
//! and saves it in the project's `.betterstudio/answers/`. The Studio side is
//! `betterstudio_adapter_studio::capture`.

use betterstudio_adapter_studio::capture::{
    CameraAt, CaptureRequest, Captured, Mode, Place, Viewport,
};
use betterstudio_adapter_studio::errors;
use betterstudio_protocol::{DurationClass, OperationError};
use betterstudio_toolkit::picture::{self, Unusable};
use schemars::JsonSchema;
use serde::Serialize;

use super::{STUDIO, SavedFile, Tool, ToolInfo, ToolRun, bad_value};

/// The longest a `studio_id` may be, in bytes. Studio's are 36.
const STUDIO_ID_BYTES: usize = 256;

/// How much the picture's shape may differ from the 3D view's before the answer says so.
const SAME_SHAPE: f64 = 0.05;

/// The tool.
#[derive(Debug, Clone, Copy)]
pub struct StudioCapture;

/// What `studio.capture` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CaptureAnswer {
    /// The picture. It was opened, and shows more than one flat colour; what it shows is for whoever
    /// looks at it.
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
                          the mode, and where the camera was and looked. With a camera, takes it \
                          from there: the person's camera moves for a second or two and is put \
                          back. Fails if the picture is one flat colour or can't be opened, if the \
                          camera isn't where it was asked to be, or if Studio isn't seen drawing \
                          the view, as when it is minimised. It can't tell what the picture shows: \
                          look at it. That it is new is judged only by counting the frames Studio \
                          draws, and in a playtest the game's own scripts can change the view.",
            duration: DurationClass::Seconds,
            cost: "Two execute_luau calls, or four with a camera, and one more if an answer is \
                   lost; each adds one undo waypoint in that Studio and empties its Redo. Waits its turn behind the live edits, test runs and other captures \
                   there, at most a third of its time.",
            needs: &[(
                STUDIO,
                "Roblox Studio with the place open and its MCP server on, to take the picture in.",
            )],
            changes: &[
                (
                    "undo_waypoints",
                    "Studio's undo history gets one step for each execute_luau call: two, or four \
                     with a camera, and one more if an answer is lost. They change nothing in the \
                     place, but whatever the person could still Redo is lost.",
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
        let id = &input.studio_id;
        if id.is_empty() || id.len() > STUDIO_ID_BYTES || id.chars().any(char::is_control) {
            let problem =
                format!("must be 1 to {STUDIO_ID_BYTES} bytes with no control characters");
            return Err(bad_value("studio_id", &problem));
        }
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
        let seen = picture::check(&captured.picture).map_err(|why| {
            let (reason, message) = match why {
                Unusable::Blank => (
                    "blank_picture",
                    "Studio's picture is one flat colour, so it shows nothing. The 3D view may be \
                     hidden, or the camera may be inside something or look at nothing."
                        .to_string(),
                ),
                Unusable::Unreadable(why) => {
                    ("unreadable_picture", format!("Studio's picture {why}."))
                }
            };
            OperationError {
                message,
                ..errors::capture_failed(&studio_id, reason, None)
            }
        })?;
        let shape = |width: f64, height: f64| width / height;
        let view = shape(captured.viewport.width, captured.viewport.height);
        let picture = shape(seen.width.into(), seen.height.into());
        if (picture / view - 1.0).abs() > SAME_SHAPE {
            run.warn(
                "The picture's shape isn't the 3D view's, so it may show more or less than the view.",
            );
        }
        let extension = if seen.format == "jpeg" { "jpg" } else { "png" };
        let file = run.save(extension, &captured.picture)?;
        Ok(CaptureAnswer {
            picture: SavedPicture {
                file,
                format: seen.format.to_string(),
                width: seen.width,
                height: seen.height,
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
