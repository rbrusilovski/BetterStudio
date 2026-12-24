//! `studio.capture`'s Studio side against the fake Studio (roadmap 2A). What the fake's camera and
//! pictures do is in `tests/support/fake_capture.rs`.
//!
//! Nearly every test ends by checking that the camera is where it started: that must hold however a
//! capture ends.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use betterstudio_adapter_studio::capture::{
    CameraView, CaptureRequest, Captured, MARK_SETTLES, Mode, Viewport,
};
use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::test_support::{call, connection, cut_next_call, linger};
use betterstudio_adapter_studio::{ReadRequest, StudioAdapter, StudioTool};
use betterstudio_protocol::{ErrorCode, OperationError};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

use crate::support::{
    LogDir, STUDIO, adapter, adapter_with_timeout, fixtures, patient_config, world_config,
};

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
    let shot = take(&a, &here()).await.unwrap();
    assert_eq!(shot.mode, Mode::Play);
    assert_eq!(log.count("picture Client"), 1);
    a.shutdown().await;
}

/// Real Studio takes the camera back there, so it isn't tried.
#[tokio::test]
async fn another_camera_in_a_playtest_is_refused_before_anything_runs() {
    let log = LogDir::new();
    let err = fails("playtest=already", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_in_playtest");
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert!(!err.retriable && !maybe_moved(&err));
    assert!(err.message.contains("Leave out `camera`"), "{err:?}");
    assert_eq!(log.count("tools/call execute_luau"), 0);
    assert_eq!(log.count("tools/call screen_capture"), 0);
}

/// How often the mark was drawn and taken away.
fn marks(log: &LogDir) -> (usize, usize) {
    (log.count("mark put"), log.count("mark taken"))
}

/// Whatever is drawn on it: a plugin's notice, or the place's own full-screen menu.
#[tokio::test]
async fn a_hidden_view_is_told_by_the_mark_in_its_picture() {
    for scenario in ["hidden", "hidden_notice", "menu_hidden"] {
        for request in [here(), aside()] {
            let log = LogDir::new();
            let a = adapter(&format!("capture={scenario}"), &log);
            let shot = take(&a, &request).await.unwrap();
            let err = shot.check(STUDIO).unwrap_err();
            assert_eq!(reason(&err), "view_hidden", "{scenario}");
            assert!(err.retriable, "{err:?}");
            assert_eq!(marks(&log), (1, 1), "{scenario}");
            a.shutdown().await;
        }
    }
}

/// However dark it is. Where the mark isn't proven yet, such a picture is still refused.
#[tokio::test]
async fn a_shown_view_is_told_by_the_marks_absence() {
    for (scenario, plain) in [("menu", false), ("real", false), ("night", true)] {
        let log = LogDir::new();
        let a = adapter(&format!("capture={scenario}"), &log);
        let shot = take(&a, &here()).await.unwrap();
        a.shutdown().await;
        assert_eq!((shot.mark, marks(&log)), (Ok(()), (1, 1)));
        assert!(shot.warnings.is_empty(), "{:?}", shot.warnings);
        match shot.check(STUDIO) {
            Ok(seen) => assert!(
                seen.plain == plain
                    && seen.by_mark.is_ok() == MARK_SETTLES
                    && (MARK_SETTLES || !plain),
                "{scenario}"
            ),
            Err(err) => {
                assert_eq!(reason(&err), "blank_picture", "{scenario}");
                assert!(plain && !MARK_SETTLES, "{scenario}");
            }
        }
    }
}

/// Nobody can see whether Studio really drew the mark, so a picture that looks like a hidden view, or
/// is plain in any colour but black, isn't taken for a shown one only because the mark isn't in it.
#[tokio::test]
async fn a_plain_picture_is_never_accepted_on_a_missing_mark_alone_unless_black() {
    for scenario in ["hidden", "hidden_notice", "blank"] {
        let log = LogDir::new();
        let a = adapter(&format!("capture={scenario},capture=mark_unseen"), &log);
        let shot = take(&a, &here()).await.unwrap();
        a.shutdown().await;
        assert_eq!(shot.mark, Ok(()));
        assert_eq!(
            reason(&shot.check(STUDIO).unwrap_err()),
            "blank_picture",
            "{scenario}"
        );
    }
}

/// Real Studio draws no mark after Cmd+Shift+G in a playtest. So unless Studio's own count shows that it
/// did, a picture there is only given if the game's own interface can't be hiding that the view behind
/// it is empty.
#[tokio::test]
async fn in_a_playtest_a_missing_mark_never_vouches_for_a_menu() {
    for (scenario, why) in [
        ("menu_hidden,capture=mark_unseen", Some("menu_covers_view")),
        ("menu,capture=rise_lost", Some("menu_covers_view")),
        ("menu,capture=fall_lost", Some("menu_covers_view")),
        ("real,capture=cover_unknown", Some("menu_covers_view")),
        (
            "real,capture=cover_unknown,capture=thin_view",
            Some("menu_covers_view"),
        ),
        ("menu,capture=no_mark", Some("menu_covers_view")),
        ("hidden,capture=no_mark", Some("blank_picture")),
        (
            "real,capture=rise_lost,capture=menu_opens",
            Some("menu_covers_view"),
        ),
        (
            "real,capture=rise_lost,capture=menu_closes",
            Some("menu_covers_view"),
        ),
        ("menu_hidden", Some("view_hidden")),
        ("hidden,capture=mark_unseen", Some("blank_picture")),
        ("night,capture=rise_lost", Some("blank_picture")),
        ("real,capture=rise_lost", None),
    ] {
        let log = LogDir::new();
        let a = adapter(&format!("playtest=already,capture={scenario}"), &log);
        let mut shot = take(&a, &here()).await.unwrap();
        a.shutdown().await;
        let found = shot.check(STUDIO);
        assert_eq!(found.as_ref().err().map(reason), why, "{scenario}");
        if let Err(err) = &found {
            let said = &err.details.as_ref().unwrap()["playtest"];
            assert_eq!(said["mark_counted"], shot.counted, "{scenario}");
            assert_eq!(said["interface_covers"], serde_json::json!(shot.covered));
            // What to do, each only where it can help.
            let menu = why == Some("menu_covers_view");
            let windows = menu && !MARK_SETTLES;
            let no_mark = !windows && shot.mark.is_err();
            let not_counted = !windows && shot.mark.is_ok() && !shot.counted;
            for (advice, expected) in [
                ("close it and try again", menu),
                (
                    "closing a menu may not help",
                    menu && shot.covered.is_none(),
                ),
                ("On Windows nothing else helps yet", windows),
                ("press Cmd+Shift+G", not_counted),
                ("don't press it", not_counted),
                ("mark can't settle it", no_mark),
                (
                    "ask the person to look in Studio",
                    windows || no_mark || not_counted,
                ),
            ] {
                let said = err.message.contains(advice);
                assert_eq!(said, expected, "{scenario}: {advice}: {}", err.message);
            }
            if no_mark && let Err(why) = shot.mark {
                assert!(err.message.contains(why), "{scenario}: {}", err.message);
            }
        }
        if let Ok(seen) = found {
            assert!(seen.by_mark.is_err());
            for (covered, accepted) in [(0.39, true), (0.4, false), (f64::NAN, false)] {
                shot.covered = Some(covered);
                assert_eq!(shot.check(STUDIO).is_ok(), accepted, "{covered}");
            }
        }
    }
}

/// With the count, a menu or a night in a playtest is as good as in Edit.
#[tokio::test]
async fn in_a_playtest_a_missing_mark_that_was_counted_vouches() {
    for scenario in ["menu", "night", "real"] {
        let log = LogDir::new();
        let a = adapter(&format!("playtest=already,capture={scenario}"), &log);
        let shot = take(&a, &here()).await.unwrap();
        a.shutdown().await;
        assert!(shot.counted);
        let found = shot.check(STUDIO);
        assert_eq!(
            found.is_ok_and(|seen| seen.by_mark.is_ok()),
            MARK_SETTLES,
            "{scenario}"
        );
    }
}

/// The mark can't be read in a picture much smaller than the view, so not finding it there says
/// nothing.
#[tokio::test]
async fn a_picture_too_small_for_the_mark_must_show_something_itself() {
    let log = LogDir::new();
    let a = adapter("capture=night", &log);
    let mut shot = take(&a, &here()).await.unwrap();
    a.shutdown().await;
    assert_eq!(shot.check(STUDIO).is_ok(), MARK_SETTLES);
    shot.viewport = Viewport {
        width: 5120.0,
        height: 2880.0,
    };
    let err = shot.check(STUDIO).unwrap_err();
    assert_eq!(reason(&err), "blank_picture");
}

/// Without a mark that was there before and after, its absence proves nothing: the picture must show
/// something by itself.
#[tokio::test]
async fn without_a_sure_mark_the_picture_alone_decides() {
    for lost in ["no_mark", "mark_goes", "thin_view"] {
        for (scenario, accepted) in [("real", true), ("night", false), ("blank", false)] {
            let log = LogDir::new();
            let a = adapter(&format!("capture={scenario},capture={lost}"), &log);
            let shot = take(&a, &here()).await.unwrap();
            assert!(shot.mark.is_err(), "{lost}");
            a.shutdown().await;
            let found = shot.check(STUDIO);
            assert_eq!(found.is_ok(), accepted, "{lost}, {scenario}: {found:?}");
            match found {
                Ok(seen) => assert!(seen.by_mark.is_err(), "{lost}"),
                Err(err) => assert_eq!(reason(&err), "blank_picture"),
            }
        }
    }
}

/// The mark is taken away however the capture ends, also when nothing else was done yet.
#[tokio::test]
async fn no_mark_stays_behind() {
    for (scenario, request) in [
        ("capture=not_drawing", here()),
        ("capture=small_view", here()),
        ("capture=shrinks", aside()),
        ("capture=error", here()),
        ("capture=none", aside()),
        ("playtest=already,capture=play_ends_early", here()),
    ] {
        let log = LogDir::new();
        fails(scenario, &request, &log).await;
        let (put, taken) = marks(&log);
        assert_eq!(put, taken, "{scenario}: {:?}", log.lines());
    }
    // Before the camera is where the picture is taken from, nobody has to see it.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    take(&a, &aside()).await.unwrap();
    a.shutdown().await;
    let lines = log.lines();
    let at = |what: &str| lines.iter().position(|l| l.starts_with(what)).unwrap();
    assert!(at("camera ") < at("mark put") && at("mark put") < at("picture Edit"));
}

/// Judged on real Studio's own pictures: the white one it gave with a script tab in front, and ones
/// that show the view.
#[tokio::test]
async fn a_hidden_views_picture_shows_nothing() {
    let log = LogDir::new();
    let a = adapter("capture=hidden,capture=no_mark", &log);
    let shot = take(&a, &here()).await.unwrap();
    let err = shot.check(STUDIO).unwrap_err();
    assert_eq!(reason(&err), "blank_picture");
    assert!(err.retriable && err.message.contains("make it bigger"));
    let viewport = &err.details.as_ref().unwrap()["viewport"];
    assert_eq!(
        *viewport,
        serde_json::json!({ "width": 1280.0, "height": 720.0 })
    );
    a.shutdown().await;

    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for real in [
        "adapters/studio/tests/fixtures/pictures/real.jpg",
        "docs/survey/2E-local-build/results-macos/1-build.jpg",
        "docs/survey/2E-local-build/results-macos/4-edit.jpg",
        "docs/survey/2E-local-build/results-macos/4-playtest-built-by-client.jpg",
    ] {
        let shot = Captured {
            picture: std::fs::read(repo.join(real)).unwrap(),
            ..shot.clone()
        };
        assert!(shot.check(STUDIO).is_ok(), "{real}, from real Studio");
    }
}

/// `shot` with another picture, of a view of `width` by `height`.
fn pictured(shot: &Captured, picture: DynamicImage, (width, height): (f64, f64)) -> Captured {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
    Captured {
        picture: bytes.into_inner(),
        mark: Err("the picture alone is to decide"),
        no_mark: None,
        viewport: Viewport { width, height },
        ..shot.clone()
    }
}

/// Nearly white, a little shaded: one flat colour to the check, but not mostly exactly one.
fn shaded(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        Rgb([(250 + (x / 40 + y / 40) % 5) as u8; 3])
    })
}

/// How real Studio draws its cube in a small view isn't known. This is the worst that `CUBE` allows
/// for: three times as big as in the real picture, whose view was 848 by 670, in every other view.
/// The rest is a little shaded, so that only leaving out the corner can tell.
#[tokio::test]
async fn a_hidden_view_shows_nothing_at_any_size() {
    let log = LogDir::new();
    let a = adapter("capture=hidden,capture=no_mark", &log);
    let shot = take(&a, &here()).await.unwrap();
    a.shutdown().await;
    let real = image::load_from_memory(&shot.picture).unwrap();
    let as_it_was = pictured(&shot, real.clone(), (848.0, 670.0)).check(STUDIO);
    assert_eq!(reason(&as_it_was.unwrap_err()), "blank_picture");
    let cube = real.crop_imm(real.width() - 170, 0, 170, 196);

    for view in [
        (361.0, 300.0),
        (300.0, 361.0),
        (330.0, 863.0),
        (640.0, 370.0),
        (800.0, 330.0),
        (848.0, 670.0),
        (2732.0, 2160.0),
    ] {
        // Studio's pictures are 1080 high.
        let width = (1080.0 * view.0 / view.1) as u32;
        let grown = |side: u32| (f64::from(side) * 3.0 * 670.0 / view.1) as u32;
        let cube = cube.resize_exact(grown(170), grown(196), FilterType::Triangle);
        let mut picture = shaded(width, 1080);
        let left = i64::from(width) - i64::from(cube.width());
        image::imageops::overlay(&mut picture, &cube.into_rgb8(), left, 0);
        let err = pictured(&shot, picture.into(), view).check(STUDIO);
        assert_eq!(reason(&err.unwrap_err()), "blank_picture", "{view:?}");
    }
}

/// Too small is a view that is small both ways. Found only after the camera was moved, it is a failure
/// and no refusal, and the camera goes back.
#[tokio::test]
async fn a_view_is_too_small_only_both_ways() {
    let log = LogDir::new();
    let a = adapter("capture=narrow_view,capture=real", &log);
    let shot = take(&a, &here()).await.unwrap();
    a.shutdown().await;
    assert!(shot.check(STUDIO).is_ok());

    for (scenario, code) in [
        ("capture=small_view", ErrorCode::CapabilityUnavailable),
        ("capture=shrinks", ErrorCode::Internal),
    ] {
        let log = LogDir::new();
        let err = fails(scenario, &aside(), &log).await;
        assert_eq!((err.code, reason(&err)), (code, "view_too_small"));
        assert_eq!(err.details.as_ref().unwrap()["viewport"]["width"], 360.0);
        assert!(err.retriable && !maybe_moved(&err), "{err:?}");
        assert_eq!(log.count("tools/call screen_capture"), 0);
        assert_eq!(moved_and_back(&log), scenario == "capture=shrinks");
    }
}

/// Leaving out the corner costs no more good pictures than it must.
#[tokio::test]
async fn a_shown_view_passes_wherever_something_shows_outside_the_corner() {
    let log = LogDir::new();
    let a = adapter("capture=real", &log);
    let shot = take(&a, &here()).await.unwrap();
    a.shutdown().await;
    let real = image::load_from_memory(&shot.picture).unwrap();
    for view in [(361.0, 300.0), (300.0, 361.0), (330.0, 863.0)] {
        let shown = pictured(&shot, real.clone(), view).check(STUDIO);
        assert!(shown.is_ok(), "{view:?}: {shown:?}");
    }

    for (place, x, y, shows) in [
        ("top left", 100, 100, true),
        ("bottom left", 100, 900, true),
        ("bottom right", 1200, 900, true),
        ("top right", 1200, 100, false),
    ] {
        // A plain wall, a little shaded. One of exactly one colour is refused.
        let mut picture = shaded(1366, 1080);
        let thing = RgbImage::from_pixel(60, 60, Rgb([90; 3]));
        image::imageops::overlay(&mut picture, &thing, x, y);
        let shown = pictured(&shot, picture.into(), (848.0, 670.0)).check(STUDIO);
        assert_eq!(shown.is_ok(), shows, "{place}: {shown:?}");
    }
}

/// The cube and the notice as big as real Studio drew them on a view of 848 by 670, in smaller ones
/// too.
#[tokio::test]
async fn a_hidden_view_with_a_plugins_notice_on_it_shows_nothing() {
    let log = LogDir::new();
    let a = adapter("capture=hidden_notice,capture=no_mark", &log);
    let shot = take(&a, &here()).await.unwrap();
    a.shutdown().await;
    let made = image::load_from_memory(&shot.picture).unwrap();
    let cube = made.crop_imm(1200, 0, 166, 192);
    let notice = made.crop_imm(806, 895, 560, 185);
    for view in [
        (848.0, 670.0),
        (1919.0, 1079.0),
        (361.0, 300.0),
        (296.0, 371.0),
        (330.0, 863.0),
    ] {
        let width = (1080.0 * view.0 / view.1) as u32;
        let mut picture = RgbImage::from_pixel(width, 1080, Rgb([25, 26, 31]));
        for (drawn, at_the_bottom) in [(&cube, false), (&notice, true)] {
            let sized = |side: u32| (f64::from(side) * 670.0 / view.1) as u32;
            let (wide, high) = (sized(drawn.width()), sized(drawn.height()));
            let drawn = drawn.resize_exact(wide, high, FilterType::Triangle);
            let top = if at_the_bottom { 1080 - high } else { 0 };
            let left = i64::from(width) - i64::from(wide);
            image::imageops::overlay(&mut picture, &drawn.into_rgb8(), left, i64::from(top));
        }
        let err = pictured(&shot, picture.into(), view).check(STUDIO);
        assert_eq!(reason(&err.unwrap_err()), "blank_picture", "{view:?}");
    }
}

#[tokio::test]
async fn without_a_view_to_show_it_refuses_and_takes_no_picture() {
    for (scenario, why) in [
        ("no_studios", "studio_not_listed"),
        ("no_studio_connected", "studio_not_listed"),
        ("playtest=silent", "studio_busy"),
        ("capture=other_view", "other_view"),
        ("capture=not_drawing", "not_drawing"),
        ("capture=small_view", "view_too_small"),
        ("capture=no_camera", "no_camera"),
        ("capture=frames_unknown", "drawing_unknown"),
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
            assert!(never_moved(&log), "{scenario}");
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
}

#[tokio::test]
async fn a_camera_that_cant_be_put_back_is_said() {
    let log = LogDir::new();
    let err = fails("capture=stuck", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_not_back");
    assert!(maybe_moved(&err));
    // Nothing said of it isn't a yes.
    let err = fails("capture=silent_on_back", &aside(), &LogDir::new()).await;
    assert_eq!(reason(&err), "camera_not_back");
    assert!(maybe_moved(&err));
}

#[tokio::test]
async fn a_studio_that_keeps_nothing_never_has_its_camera_moved() {
    let log = LogDir::new();
    let err = fails("capture=forgets", &aside(), &log).await;
    assert_eq!(reason(&err), "camera_not_kept");
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert!(never_moved(&log) && !maybe_moved(&err));
    // From the person's camera it works.
    let log = LogDir::new();
    let a = adapter("capture=forgets", &log);
    take(&a, &here()).await.unwrap();
    a.shutdown().await;
}

/// Studio forgets where the camera was once it is moved: BetterStudio never says that it is back.
#[tokio::test]
async fn a_studio_that_forgets_the_move_is_never_said_to_have_its_camera_back() {
    let log = LogDir::new();
    let err = fails("capture=forgets_the_move", &aside(), &log).await;
    assert_eq!(
        (err.code, reason(&err)),
        (ErrorCode::Internal, "camera_not_back")
    );
    assert!(maybe_moved(&err) && !moved_and_back(&log));
    for scenario in [
        "capture=forgets_the_move,die_on=screen_capture",
        // The second try's answer is no better informed than the first's.
        "capture=forgets_the_move,never_answer=4:execute_luau",
    ] {
        let log = LogDir::new();
        let a = StudioAdapter::new(world_config(scenario, &log, Duration::from_secs(5)));
        let err = take(&a, &aside()).await.unwrap_err();
        assert!(maybe_moved(&err), "{scenario}: {err:?}");
        a.shutdown().await;
    }
    let log = LogDir::new();
    let silent = "capture=forgets_the_move,never_answer=1:screen_capture";
    let err = stopped_at(silent, "tools/call screen_capture", &log).await;
    assert!(maybe_moved(&err), "{err:?}");
}

#[tokio::test]
async fn a_playtest_that_ends_before_the_first_look_is_a_refusal_that_says_so() {
    let log = LogDir::new();
    let scenario = "playtest=already,capture=play_ends_early";
    let err = fails(scenario, &here(), &log).await;
    assert_eq!(reason(&err), "view_changed", "{err:?}");
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert!(err.retriable && !maybe_moved(&err));
}

/// Nothing that fails after the camera was moved, or a picture asked for, reads as a refusal: then
/// something had happened, and trying again can help.
#[tokio::test]
async fn a_failure_halfway_is_never_a_refusal() {
    for (scenario, request) in [
        ("answer_unreadable=1:screen_capture", here()),
        ("answer_unreadable=1:screen_capture", aside()),
        ("answer_unreadable=2:execute_luau", aside()),
        ("answer_unreadable=3:execute_luau", aside()),
        ("capture=aim_errors", aside()),
        ("capture=ignores_aim", aside()),
        ("capture=error", here()),
        ("playtest=already,capture=play_ends", here()),
    ] {
        let log = LogDir::new();
        let err = fails(scenario, &request, &log).await;
        assert_eq!(err.code, ErrorCode::Internal, "{scenario}: {err:?}");
        assert!(err.retriable, "{scenario}: {err:?}");
        if scenario.ends_with("play_ends") {
            assert_eq!(reason(&err), "view_changed");
            assert!(!maybe_moved(&err), "{err:?}");
        } else if request.camera.is_some() && scenario != "capture=ignores_aim" {
            assert!(!maybe_moved(&err), "{scenario}: {err:?}");
            assert!(never_moved(&log) || moved_and_back(&log), "{scenario}");
        }
    }
}

/// The camera is moved and nobody puts it back: the server's answers stop, and BetterStudio with it.
async fn lose_a_capture(log: &LogDir) {
    let moved = || log.count("luau capture look") == 2;
    lose_a_capture_once(moved, "never_answer=3:execute_luau", log).await;
}

/// The same in `scenario`, once `happened`.
async fn lose_a_capture_once(happened: impl Fn() -> bool, scenario: &str, log: &LogDir) {
    let a = StudioAdapter::new(world_config(scenario, log, Duration::from_secs(60)));
    let request = aside();
    let nobody_asks = || false;
    let capture = a.capture(&request, &nobody_asks);
    let moved = async {
        while !happened() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        done = capture => panic!("{done:?}"),
        () = moved => {}
    }
    a.shutdown().await;
    assert!(!moved_and_back(log));
}

/// What a new BetterStudio's first capture gives after that.
async fn after_a_lost_capture(next: &CaptureRequest) -> (Captured, LogDir) {
    let log = LogDir::new();
    lose_a_capture(&log).await;
    let b = StudioAdapter::new(patient_config("normal", &log));
    let shot = take(&b, next).await.unwrap();
    b.shutdown().await;
    (shot, log)
}

#[tokio::test]
async fn the_capture_after_a_lost_one_gives_the_person_their_own_camera_back() {
    let other = from([0.0, 90.0, 0.0], [0.0; 3]);
    let (shot, log) = after_a_lost_capture(&other).await;
    assert_eq!(shot.camera.position, [0.0, 90.0, 0.0]);
    assert_eq!(shot.warnings.len(), 1, "it says so: {:?}", shot.warnings);
    assert!(moved_and_back(&log), "{:?}", log.lines());

    let (shot, log) = after_a_lost_capture(&here()).await;
    assert_eq!(shot.camera.position, [8.0, 12.0, 40.0]);
    assert_eq!(shot.picture, picture("scene.jpg"));
    assert!(moved_and_back(&log), "{:?}", log.lines());
}

#[tokio::test]
async fn a_camera_the_person_moved_after_a_lost_capture_is_said_to_be_left_there() {
    let log = LogDir::new();
    let scenario = "capture=person_moves,answer_late=1:screen_capture:20000";
    let nudged = || log.lines().iter().any(|l| l.starts_with("camera -77.0"));
    lose_a_capture_once(nudged, scenario, &log).await;
    let b = StudioAdapter::new(patient_config("normal", &log));
    let shot = take(&b, &here()).await.unwrap();
    b.shutdown().await;
    assert_eq!(shot.camera.position[0], -77.0);
    let said = &shot.warnings[0];
    assert!(said.contains("left where it is now"), "{said}");
}

#[tokio::test]
async fn studio_puts_the_camera_back_itself_by_the_end_of_the_lost_runs_time() {
    let log = LogDir::new();
    let ends = Instant::now() + Duration::from_secs(12);
    deadline::within(ends, lose_a_capture(&log)).await;
    tokio::time::sleep_until(ends.into()).await;
    let a = StudioAdapter::new(world_config("normal", &log, Duration::from_secs(5)));
    let shot = take(&a, &here()).await.unwrap();
    let said = &shot.warnings[0];
    assert!(said.contains("Studio has put it back"), "{said}");
    assert!(moved_and_back(&log));
    a.shutdown().await;
}

#[tokio::test]
async fn studios_server_dying_during_the_picture_still_puts_the_camera_back() {
    let log = LogDir::new();
    let config = patient_config("die_on=screen_capture", &log);
    let a = StudioAdapter::new(config);
    let err = take(&a, &aside()).await.unwrap_err();
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());
    a.shutdown().await;
}

#[tokio::test]
async fn a_lost_answer_to_the_putting_back_is_asked_for_again() {
    // The fourth chunk puts it back, and its answer never comes.
    let log = LogDir::new();
    let config = world_config("never_answer=4:execute_luau", &log, Duration::from_secs(20));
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

/// Runs a capture, and stops it once the fake has logged `line`. Says what it failed with, when it
/// was stopped and how long it took after that: never longer than a cancelled tool may (decision
/// 0017).
async fn stop_at(
    a: &StudioAdapter,
    line: &str,
    log: &LogDir,
) -> (OperationError, SystemTime, Duration) {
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
        (SystemTime::now(), Instant::now())
    };
    let (taken, (at, asked)) = tokio::join!(a.capture(&request, &stopped), watch);
    let took = asked.elapsed();
    assert!(took < Duration::from_millis(4500), "{:?}", log.lines());
    (taken.expect_err("it was stopped"), at, took)
}

/// [`stop_at`] in `scenario`.
async fn stopped_at(scenario: &str, line: &str, log: &LogDir) -> OperationError {
    let a = adapter_with_timeout(scenario, log, Duration::from_secs(60));
    let (err, _, _) = stop_at(&a, line, log).await;
    a.shutdown().await;
    err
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

    // While the camera is being moved, and that answer comes late or never.
    for scenario in [
        "answer_late=2:execute_luau:600",
        "never_answer=2:execute_luau",
    ] {
        let log = LogDir::new();
        let err = stopped_at(scenario, "luau capture aim", &log).await;
        assert_eq!(reason(&err), "capture_stopped");
        assert!(!maybe_moved(&err), "{err:?}");
        assert!(moved_and_back(&log), "{:?}", log.lines());
    }

    // While Studio hasn't got to the move yet: it may not happen any more after that.
    let log = LogDir::new();
    let late = "work_late=2:execute_luau:300";
    let config = world_config(late, &log, Duration::from_secs(60));
    let a = StudioAdapter::new(config);
    let request = aside();
    let asked = || log.count("tools/call execute_luau") >= 2;
    let err = a.capture(&request, &asked).await.unwrap_err();
    assert!(!maybe_moved(&err), "{err:?}");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(log.count("luau capture aim"), 1);
    assert!(never_moved(&log), "{:?}", log.lines());
    a.shutdown().await;
}

#[tokio::test]
async fn a_cancel_while_the_camera_is_put_back_ends_in_time_and_says_what_it_knows() {
    // The put-back's answer never comes, nor the second try's.
    let log = LogDir::new();
    let silent = "never_answer=4:execute_luau,never_answer=5:execute_luau";
    let err = stopped_at(silent, "luau capture done", &log).await;
    assert_eq!(reason(&err), "capture_stopped");
    assert!(maybe_moved(&err), "{err:?}");
    // The first is lost and the second comes. Each has 1.2 s to, so the second has until 2.4 s after
    // the cancel. It takes milliseconds, unless the machine holds the fake up. Only that excuses a
    // capture that can't say that the camera is back, and only the fake's log can show it. The capture
    // itself still gives up in time.
    for _ in 0..5 {
        let log = LogDir::new();
        let a = adapter_with_timeout("never_answer=4:execute_luau", &log, Duration::from_secs(60));
        let (err, cancelled, took) = stop_at(&a, "luau capture done", &log).await;
        // Whatever it says, the second try was sent, and the camera is back.
        let until = Instant::now() + Duration::from_secs(20);
        while log.count("luau capture done") < 2 {
            assert!(Instant::now() < until, "one try: {:?}", log.lines());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(moved_and_back(&log), "{:?}", log.lines());
        // The last thing the fake logs.
        let written = std::fs::metadata(log.path()).and_then(|m| m.modified());
        let second = written.unwrap().duration_since(cancelled).unwrap();
        a.shutdown().await;
        if !maybe_moved(&err) {
            return;
        }
        assert_eq!(reason(&err), "capture_stopped");
        assert!(took < Duration::from_secs(3), "given up after {took:?}");
        let held_up = second > Duration::from_millis(1800) && took > Duration::from_millis(2300);
        assert!(held_up, "came after {second:?}, given up after {took:?}");
    }
    panic!("the fake was held up each time");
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

/// Waits until no server that `a` stopped runs any longer.
async fn none_slow_to_exit(a: &StudioAdapter) {
    let until = Instant::now() + Duration::from_secs(20);
    while !a.servers_slow_to_exit().is_empty() {
        assert!(Instant::now() < until, "it never went");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_server_slow_to_exit_doesnt_keep_the_camera_from_going_back_in_time() {
    // The picture never comes, and the server it was asked of runs for longer than the capture has.
    let log = LogDir::new();
    let scenario = "never_answer=1:screen_capture";
    let a = StudioAdapter::new(world_config(scenario, &log, Duration::from_secs(60)));
    // Its start isn't part of the capture's time. The next server may take almost 3 s to start: each
    // of the capture's two tries to put the camera back has 4 s, and keeps 1 s for its calls.
    connection(&a).server_info().await.unwrap();
    linger(connection(&a), Duration::from_secs(15));
    let ends = Instant::now() + Duration::from_secs(11);
    let taken = deadline::within(ends, take(&a, &aside())).await;
    assert!(Instant::now() < ends);
    let err = taken.unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout, "{err:?}");
    assert!(!maybe_moved(&err), "{err:?}");
    assert!(moved_and_back(&log), "{:?}", log.lines());
    let first = log.pids()[0];
    assert!(log.runs(first));
    assert_eq!(a.servers_slow_to_exit(), [first]);
    none_slow_to_exit(&a).await;
    assert!(!log.runs(first));
    a.shutdown().await;
}

#[tokio::test]
async fn a_server_that_starts_for_a_cancelled_capture_isnt_lost_sight_of() {
    // Cancelling drops the start halfway. The server is ended all the same, and until it has gone it
    // is known to run, also to a shutdown.
    for shut_down in [false, true] {
        let log = LogDir::new();
        let a = adapter_with_timeout("slow_start_ms=60000", &log, Duration::from_secs(60));
        linger(
            connection(&a),
            Duration::from_secs(if shut_down { 60 } else { 3 }),
        );
        let started = || log.count("initialize") == 1;
        let err = a.capture(&here(), &started).await.unwrap_err();
        assert_eq!(reason(&err), "capture_stopped");
        let pid = log.pids()[0];
        assert!(log.runs(pid));
        assert_eq!(a.servers_slow_to_exit(), [pid]);
        if shut_down {
            assert_eq!(a.shutdown().await.left_running, [pid]);
        } else {
            none_slow_to_exit(&a).await;
            assert!(!log.runs(pid));
        }
    }
}

#[tokio::test]
async fn a_cancelled_capture_warns_of_no_server_that_goes_at_once() {
    // The server that was starting for it takes 20 ms to go: the capture waits that long, and then
    // there is nothing to warn of. On a busy machine that can take longer now and then.
    for tries_left in (0..5).rev() {
        let log = LogDir::new();
        let a = adapter_with_timeout("slow_start_ms=60000", &log, Duration::from_secs(60));
        linger(connection(&a), Duration::from_millis(20));
        let started = || log.count("initialize") == 1;
        a.capture(&here(), &started).await.unwrap_err();
        if a.servers_slow_to_exit().is_empty() {
            assert!(!log.runs(log.pids()[0]), "nothing said that it still runs");
            return;
        }
        assert!(tries_left > 0, "it always warned");
    }
}

#[tokio::test]
async fn a_cancelled_capture_warns_of_the_server_it_was_the_last_to_use() {
    // Another agent's call gave the server up, and it stayed only for the capture. Cancelling the
    // capture lets it go, but it is slow to exit.
    let log = LogDir::new();
    let scenario = "never_answer=1:list_roblox_studios,never_answer=1:execute_luau";
    let a = adapter_with_timeout(scenario, &log, Duration::from_secs(60));
    let c = connection(&a);
    c.server_info().await.unwrap();
    linger(c, Duration::from_secs(4));
    let given_up = AtomicBool::new(false);
    let other = async {
        let ends = Instant::now() + Duration::from_secs(3);
        let list = call(c, StudioTool::ListRobloxStudios, serde_json::Map::new());
        deadline::within(ends, list).await.unwrap_err();
        assert_eq!(log.count("tools/call execute_luau"), 1, "both use it");
        assert!(a.servers_slow_to_exit().is_empty(), "the capture uses it");
        given_up.store(true, Ordering::Relaxed);
    };
    let captured = async {
        while log.count("tools/call list_roblox_studios") == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let stopped = || given_up.load(Ordering::Relaxed);
        let err = a.capture(&here(), &stopped).await.unwrap_err();
        assert_eq!(reason(&err), "capture_stopped");
        assert_eq!(a.servers_slow_to_exit(), [log.pids()[0]]);
    };
    tokio::join!(other, captured);
    none_slow_to_exit(&a).await;
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn a_cancelled_capture_warns_of_no_server_that_another_agent_uses() {
    // One agent's call gave the server up. It stays for the capture and for another agent's call,
    // which still runs on it when the capture is cancelled.
    let log = LogDir::new();
    let scenario = "never_answer=1:list_roblox_studios,never_answer=1:execute_luau,\
                    never_answer=1:inspect_instance";
    let a = adapter_with_timeout(scenario, &log, Duration::from_secs(60));
    let c = connection(&a);
    c.server_info().await.unwrap();
    let (given_up, cancelled) = (AtomicBool::new(false), AtomicBool::new(false));
    let ask = |tool, time| {
        let ask = call(c, tool, serde_json::Map::new());
        deadline::within(Instant::now() + time, ask)
    };
    let sent = async |line: &str| {
        while log.count(line) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let gives_up = async {
        sent("tools/call inspect_instance").await;
        let list = ask(StudioTool::ListRobloxStudios, Duration::from_secs(3));
        list.await.unwrap_err();
        assert_eq!(log.count("tools/call execute_luau"), 1, "both use it");
        given_up.store(true, Ordering::Relaxed);
    };
    let stays = async {
        let inspect = ask(StudioTool::InspectInstance, Duration::from_secs(8));
        inspect.await.unwrap_err();
        assert!(cancelled.load(Ordering::Relaxed), "it ran until then");
    };
    let captured = async {
        sent("tools/call list_roblox_studios").await;
        let stopped = || given_up.load(Ordering::Relaxed);
        let err = a.capture(&here(), &stopped).await.unwrap_err();
        assert_eq!(reason(&err), "capture_stopped");
        assert!(a.servers_slow_to_exit().is_empty(), "it is still in use");
        cancelled.store(true, Ordering::Relaxed);
    };
    tokio::join!(gives_up, stays, captured);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn a_capture_cancelled_while_its_server_exits_warns_of_it() {
    // Its first call loses the server, and it waits for the exit when it is cancelled.
    let log = LogDir::new();
    let a = adapter_with_timeout("normal", &log, Duration::from_secs(60));
    connection(&a).server_info().await.unwrap();
    linger(connection(&a), Duration::from_secs(4));
    cut_next_call(&a, StudioTool::ListRobloxStudios, Duration::ZERO);
    let asked = std::cell::Cell::new(None);
    let stopped = || {
        if asked.get().is_none() && log.count("tools/call list_roblox_studios") == 1 {
            asked.set(Some(Instant::now()));
        }
        asked
            .get()
            .is_some_and(|at: Instant| at.elapsed() > Duration::from_millis(300))
    };
    let err = a.capture(&here(), &stopped).await.unwrap_err();
    assert_eq!(reason(&err), "capture_stopped");
    assert_eq!(a.servers_slow_to_exit(), [log.pids()[0]]);
    none_slow_to_exit(&a).await;
    a.shutdown().await;
    log.assert_all_gone();
}
