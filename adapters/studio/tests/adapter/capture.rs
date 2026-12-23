//! `studio.capture`'s Studio side against the fake Studio (roadmap 2A). What the fake's camera and
//! pictures do is in `tests/support/fake_capture.rs`.
//!
//! Nearly every test ends by checking that the camera is where it started: that must hold however a
//! capture ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::capture::{CameraView, CaptureRequest, Captured, Mode};
use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::{ReadRequest, StudioAdapter};
use betterstudio_protocol::{ErrorCode, OperationError};

use crate::support::{LogDir, STUDIO, adapter, adapter_with_timeout, fixtures, world_config};

/// Where the fake's camera starts, as it logs it.
const HOME: &str = "camera 8.0, 12.0, 40.0";

fn here() -> CaptureRequest {
    CaptureRequest {
        studio_id: STUDIO.into(),
        camera: None,
    }
}

fn from(position: [f64; 3], look_at: [f64; 3]) -> CaptureRequest {
    CaptureRequest {
        camera: Some(CameraView { position, look_at }),
        ..here()
    }
}

fn aside() -> CaptureRequest {
    from([100.0, 50.0, 0.1], [0.0, 5.0, 0.0])
}

async fn take(a: &StudioAdapter, request: &CaptureRequest) -> Result<Captured, OperationError> {
    a.capture(request, &|| false).await
}

/// What a capture in `scenario` fails with.
async fn fails(scenario: &str, request: &CaptureRequest, log: &LogDir) -> OperationError {
    let a = adapter(scenario, log);
    let err = take(&a, request).await.expect_err(scenario);
    a.shutdown().await;
    err
}

fn reason(err: &OperationError) -> &str {
    err.details.as_ref().unwrap()["reason"].as_str().unwrap()
}

fn maybe_moved(err: &OperationError) -> bool {
    let said = err.details.as_ref().unwrap()["camera"] == "maybe_moved";
    assert_eq!(said, err.message.contains("may be somewhere else"));
    said
}

/// The camera moved, and its last move was back to where it started.
fn moved_and_back(log: &LogDir) -> bool {
    let lines = log.lines();
    let mut moves = lines.iter().filter(|l| l.starts_with("camera "));
    moves.clone().count() >= 2 && moves.next_back().unwrap() == HOME
}

fn never_moved(log: &LogDir) -> bool {
    !log.lines().iter().any(|l| l.starts_with("camera "))
}

fn picture(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join("pictures").join(name)).unwrap()
}

#[tokio::test]
async fn a_picture_from_where_the_person_looks() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let shot = take(&a, &here()).await.unwrap();
    assert_eq!(shot.picture, picture("scene.jpg"), "byte for byte");
    assert_eq!(shot.mode, Mode::Edit);
    assert_eq!(shot.place.name, "fixture-run-a.rbxlx");
    assert_eq!(shot.place.place_id, None);
    assert_eq!(shot.studio_build.as_deref(), Some("0.751.0.7511598"));
    assert_eq!(shot.camera.position, [8.0, 12.0, 40.0]);
    assert_eq!(shot.camera.direction, [0.0, 0.0, -1.0]);
    assert_eq!(shot.camera.field_of_view_degrees, 70.0);
    assert_eq!(shot.camera_after, None);
    assert_eq!((shot.viewport.width, shot.viewport.height), (1280.0, 720.0));
    assert!(shot.taken_at.ends_with('Z'), "{}", shot.taken_at);
    assert!(shot.warnings.is_empty(), "{:?}", shot.warnings);
    assert!(never_moved(&log));
    // The mode is read before and after, and the camera too. (The list may be asked twice in a row
    // at first, decision 0010 rule 11.)
    let mut calls = log.lines();
    calls.retain(|l| l.starts_with("tools/call "));
    calls.dedup();
    let calls: Vec<_> = calls.iter().map(|l| &l["tools/call ".len()..]).collect();
    assert_eq!(
        calls,
        [
            "list_roblox_studios",
            "get_studio_state",
            "execute_luau",
            "screen_capture",
            "execute_luau",
            "get_studio_state",
        ]
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_picture_from_the_camera_asked_for_and_the_persons_camera_goes_back() {
    let log = LogDir::new();
    let a = adapter("cloud", &log);
    let shot = take(&a, &aside()).await.unwrap();
    assert_eq!(shot.picture, picture("elsewhere.jpg"));
    assert_eq!(shot.place.place_id, Some(123_456_789));
    let at = shot.camera.position;
    assert!((at[0] - 100.0).abs() < 0.001 && (at[1] - 50.0).abs() < 0.001);
    let way = shot.camera.direction;
    assert!(way[0] < -0.9 && way[1] < -0.4, "{way:?}");
    assert_eq!(shot.camera_after, None);
    assert!(moved_and_back(&log), "{:?}", log.lines());
    // Straight down, where "up" can't be the world's; and one more picture is the person's again.
    let down = take(&a, &from([0.0, 90.0, 0.0], [0.0; 3])).await.unwrap();
    assert_eq!(down.camera.direction[1], -1.0);
    assert!(moved_and_back(&log));
    assert_eq!(
        take(&a, &here()).await.unwrap().picture,
        picture("scene.jpg")
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_playtest_is_seen_as_its_player_sees_it() {
    let log = LogDir::new();
    let a = adapter("playtest=already", &log);
    for request in [here(), aside()] {
        let shot = take(&a, &request).await.unwrap();
        assert_eq!(shot.mode, Mode::Play);
    }
    assert_eq!(log.count("picture Client"), 2);
    assert!(moved_and_back(&log));
    a.shutdown().await;
}

#[tokio::test]
async fn without_a_view_to_show_it_refuses_and_takes_no_picture() {
    for (scenario, why) in [
        ("no_studios", "studio_not_listed"),
        ("no_studio_connected", "studio_not_listed"),
        ("playtest=silent", "studio_busy"),
        ("capture=other_view", "other_view"),
        ("capture=not_drawing", "not_drawing"),
        ("capture=no_camera", "no_camera"),
    ] {
        // Only a view that is there can have its camera moved.
        let view = scenario.starts_with("capture=");
        for request in [here(), aside()].iter().take(1 + usize::from(view)) {
            let log = LogDir::new();
            let err = fails(scenario, request, &log).await;
            assert_eq!(reason(&err), why, "{scenario}: {err:?}");
            let refused = [ErrorCode::NotConnected, ErrorCode::CapabilityUnavailable];
            assert!(refused.contains(&err.code), "{scenario}: {err:?}");
            assert_eq!(log.count("tools/call screen_capture"), 0, "{scenario}");
            assert!(!maybe_moved(&err), "{scenario}: {err:?}");
            assert!(never_moved(&log) || moved_and_back(&log), "{scenario}");
        }
    }
}

#[tokio::test]
async fn a_studio_without_its_picture_tool_says_so() {
    // The tool's schema isn't the one BetterStudio knows: `execute_luau` is missing.
    let log = LogDir::new();
    let err = fails("tool_missing", &here(), &log).await;
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable, "{err:?}");
    assert_eq!(log.count("tools/call screen_capture"), 0);
}

#[tokio::test]
async fn a_picture_that_isnt_one_is_a_failure_with_its_reason() {
    for (scenario, why) in [
        ("capture=none", "no_picture"),
        ("capture=two", "several_pictures"),
        ("capture=bad_base64", "unreadable_picture"),
    ] {
        let log = LogDir::new();
        let err = fails(scenario, &aside(), &log).await;
        assert_eq!((err.code, reason(&err)), (ErrorCode::Internal, why));
        assert!(moved_and_back(&log), "{scenario}: {:?}", log.lines());
    }
    let log = LogDir::new();
    let err = fails("capture=error", &aside(), &log).await;
    assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
    // Studio's words are data: never in the message.
    assert!(!err.message.contains("The fake Studio"), "{err:?}");
    assert!(moved_and_back(&log));
}

#[tokio::test]
async fn what_changes_under_the_picture_is_never_described_as_what_it_shows() {
    for (scenario, why) in [
        ("capture=play_begins", "view_changed"),
        ("capture=other_place", "view_changed"),
        ("capture=closes", "studio_not_listed"),
    ] {
        for request in [here(), aside()] {
            let log = LogDir::new();
            let err = fails(scenario, &request, &log).await;
            assert!(err.retriable, "{err:?}");
            if scenario == "capture=closes" {
                assert_eq!(err.code, ErrorCode::NotConnected, "{err:?}");
            } else {
                assert_eq!((err.code, reason(&err)), (ErrorCode::Internal, why));
                assert!(never_moved(&log) || moved_and_back(&log));
            }
        }
    }
}

#[tokio::test]
async fn a_person_moving_the_camera_fails_only_a_picture_from_a_camera_asked_for() {
    let log = LogDir::new();
    let a = adapter("capture=person_moves", &log);
    let shot = take(&a, &here()).await.unwrap();
    assert_eq!(shot.camera.position[0], 8.0);
    assert_eq!(shot.camera_after.unwrap().position[0], -77.0);
    assert_eq!(shot.warnings.len(), 1, "{:?}", shot.warnings);
    a.shutdown().await;

    let log = LogDir::new();
    let err = fails("capture=person_moves", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_moved");
    assert!(moved_and_back(&log));
}

#[tokio::test]
async fn a_camera_that_isnt_taken_gives_no_picture() {
    let log = LogDir::new();
    let err = fails("capture=ignores_aim", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_not_taken");
    assert_eq!(log.count("tools/call screen_capture"), 0);
    // The chunk failed after moving the camera, so where it was is lost.
    let log = LogDir::new();
    let err = fails("capture=aim_errors", &aside(), &log).await;
    assert!(maybe_moved(&err), "{err:?}");
}

#[tokio::test]
async fn a_camera_that_cant_be_put_back_is_said() {
    let log = LogDir::new();
    let err = fails("capture=stuck", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_not_back");
    assert!(maybe_moved(&err));
}

#[tokio::test]
async fn frames_that_cant_be_counted_are_a_warning() {
    let log = LogDir::new();
    let a = adapter("capture=frames_unknown", &log);
    let shot = take(&a, &here()).await.unwrap();
    assert_eq!(shot.warnings.len(), 1, "{:?}", shot.warnings);
    a.shutdown().await;
}

#[tokio::test]
async fn studios_server_dying_during_the_picture_still_puts_the_camera_back() {
    let log = LogDir::new();
    let config = world_config("die_on=screen_capture", &log, Duration::from_secs(5));
    let a = StudioAdapter::new(config);
    let err = take(&a, &aside()).await.unwrap_err();
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());
    a.shutdown().await;
}

#[tokio::test]
async fn a_lost_answer_to_the_putting_back_is_asked_for_again() {
    // The third chunk puts it back, and its answer never comes.
    let log = LogDir::new();
    let config = world_config("never_answer=3:execute_luau", &log, Duration::from_secs(20));
    let a = StudioAdapter::new(config);
    let err = take(&a, &aside()).await.unwrap_err();
    assert!(!maybe_moved(&err), "{err:?}");
    assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());
    a.shutdown().await;
}

#[tokio::test]
async fn a_picture_that_never_comes_ends_in_time_to_put_the_camera_back() {
    let log = LogDir::new();
    let scenario = "never_answer=1:screen_capture";
    let a = StudioAdapter::new(world_config(scenario, &log, Duration::from_secs(60)));
    let ends = Instant::now() + Duration::from_secs(11);
    let err = deadline::within(ends, take(&a, &aside()))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout, "{err:?}");
    assert!(Instant::now() < ends);
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());
    a.shutdown().await;
}

/// Runs a capture in `scenario`, stops it once the fake has logged `line`, and says what it failed
/// with. Fails if that took longer than a cancelled tool may (decision 0017).
async fn stopped_at(scenario: &str, line: &str, log: &LogDir) -> OperationError {
    let a = adapter_with_timeout(scenario, log, Duration::from_secs(60));
    let stop = AtomicBool::new(false);
    let request = aside();
    let stopped = || stop.load(Ordering::Relaxed);
    let watch = async {
        let until = Instant::now() + Duration::from_secs(20);
        while log.count(line) == 0 {
            assert!(Instant::now() < until, "{line}: {:?}", log.lines());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.store(true, Ordering::Relaxed);
        Instant::now()
    };
    let (taken, asked) = tokio::join!(a.capture(&request, &stopped), watch);
    assert!(asked.elapsed() < Duration::from_millis(4500), "{scenario}");
    a.shutdown().await;
    taken.expect_err(scenario)
}

#[tokio::test]
async fn a_cancel_puts_the_camera_back_first() {
    // While the picture is taken.
    let log = LogDir::new();
    let err = stopped_at(
        "never_answer=1:screen_capture",
        "tools/call screen_capture",
        &log,
    )
    .await;
    assert_eq!(reason(&err), "capture_stopped");
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());

    // While the camera is being moved: it waits for where it was.
    let log = LogDir::new();
    let err = stopped_at("answer_late=1:execute_luau:600", "luau capture aim", &log).await;
    assert_eq!(reason(&err), "capture_stopped");
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());

    // And if that never comes, it says so.
    let log = LogDir::new();
    let err = stopped_at("never_answer=1:execute_luau", "luau capture aim", &log).await;
    assert!(maybe_moved(&err), "{err:?}");
}

#[tokio::test]
async fn a_cancel_before_the_start_does_nothing_in_studio() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let err = a.capture(&aside(), &|| true).await.unwrap_err();
    assert_eq!(reason(&err), "capture_stopped");
    assert!(never_moved(&log));
    a.shutdown().await;
}

#[tokio::test]
async fn it_takes_the_picture_in_the_studio_it_was_asked_for() {
    let log = LogDir::new();
    let a = adapter("two_studios", &log);
    let mut request = here();
    request.studio_id = "<studio-id-2>".into();
    take(&a, &request).await.unwrap();
    request.studio_id = "<studio-id-3>".into();
    let err = take(&a, &request).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotConnected, "{err:?}");
    assert_eq!(log.count("tools/call screen_capture"), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn a_place_named_in_another_language_keeps_its_name() {
    let log = LogDir::new();
    let a = adapter("place=място 🏝️ 場所.rbxlx", &log);
    let shot = take(&a, &here()).await.unwrap();
    assert_eq!(shot.place.name, "място 🏝️ 場所.rbxlx");
    // Other reads go on as before.
    let read = ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: "Workspace.Baseplate".into(),
        properties: None,
    };
    a.read(&read).await.unwrap();
    a.shutdown().await;
}
