//! `studio.capture` on a real Roblox Studio (roadmap 2A): what the fake Studio can't show. Run only
//! as `LIVE_CAPTURE.md` says, with a `fixture-run-*` copy of the fixture place open; the shared
//! guard refuses any other place. It moves the view's camera and puts it back, and changes nothing
//! else. Each test writes `<test>.json` and its pictures to `BETTERSTUDIO_EVIDENCE_DIR`, which must
//! be outside the repo: a picture shows whatever Studio's 3D view does. What happens when BetterStudio
//! is killed is in `core/tests/live_capture.rs`, which has a daemon to kill.

#[allow(dead_code)]
mod live_common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::capture::{CameraAt, CameraView, CaptureRequest, Captured, Mode};
use betterstudio_protocol::OperationError;
use live_common::{Evidence, choose_fixture, fake_adapter, ms, say};
use serde_json::json;

/// How long a step waits for the person.
const WAIT: Duration = Duration::from_secs(90);

/// How long the person has to minimise Studio: nothing tells the test when they have.
const MINIMISE: Duration = Duration::from_secs(20);

struct Live {
    adapter: StudioAdapter,
    studio_id: String,
    evidence: Evidence,
    folder: PathBuf,
    taken: usize,
    /// The hands-on steps that were never seen.
    missed: Vec<String>,
}

impl Live {
    async fn start(test: &str) -> Self {
        let folder = std::env::var_os("BETTERSTUDIO_EVIDENCE_DIR").filter(|d| !d.is_empty());
        let folder = PathBuf::from(folder.expect("set BETTERSTUDIO_EVIDENCE_DIR"));
        let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
        Self::with(StudioAdapter::from_env(), chosen, folder, test).await
    }

    async fn with(
        adapter: StudioAdapter,
        chosen: Option<String>,
        folder: PathBuf,
        test: &str,
    ) -> Self {
        let (studio_id, ids) = match choose_fixture(&adapter, chosen).await {
            Ok(found) => found,
            Err(why) => {
                adapter.shutdown().await;
                panic!("live test guard: {why}");
            }
        };
        std::fs::create_dir_all(&folder).unwrap();
        Self {
            adapter,
            studio_id,
            evidence: Evidence::new(folder.clone(), test, ids),
            folder,
            taken: 0,
            missed: Vec::new(),
        }
    }

    fn request(&self, camera: Option<CameraView>) -> CaptureRequest {
        CaptureRequest {
            studio_id: self.studio_id.clone(),
            camera,
        }
    }

    /// Takes a picture and checks it as the tool does. Gives the picture also if it is no good.
    async fn shoot(
        &self,
        camera: Option<CameraView>,
    ) -> (Result<Captured, OperationError>, Option<Vec<u8>>) {
        let request = self.request(camera);
        let taken = self.adapter.capture(&request, &|| false).await;
        let picture = taken.as_ref().ok().map(|shot| shot.picture.clone());
        let taken = taken.and_then(|shot| shot.check(&self.studio_id).map(|_| shot));
        (taken, picture)
    }

    /// Takes a picture, and saves and records it as `step`.
    async fn take(
        &mut self,
        step: &str,
        camera: Option<CameraView>,
    ) -> Result<Captured, OperationError> {
        let started = Instant::now();
        let (taken, picture) = self.shoot(camera).await;
        self.record(step, started, &taken, picture);
        taken
    }

    /// Saves the picture and what was said of it.
    fn record(
        &mut self,
        step: &str,
        started: Instant,
        taken: &Result<Captured, OperationError>,
        picture: Option<Vec<u8>>,
    ) {
        self.taken += 1;
        let step = format!("{:02}-{step}", self.taken);
        let mut said = json!({ "ms": ms(started) });
        if let Some(picture) = picture {
            let name = format!("{step}.jpg");
            std::fs::write(self.folder.join(&name), picture).unwrap();
            said["file"] = json!(name);
        }
        match taken {
            Ok(shot) => {
                said["mode"] = json!(shot.mode);
                said["place"] = json!(shot.place);
                said["camera"] = json!(shot.camera);
                said["camera_after"] = json!(shot.camera_after);
                said["viewport"] = json!(shot.viewport);
                said["frames"] = json!(shot.frames);
                said["mark"] = json!([shot.mark, shot.no_mark]);
                said["taken_at"] = json!(shot.taken_at);
                said["warnings"] = json!(shot.warnings);
            }
            // The frames that were counted are in its details.
            Err(error) => said["error"] = json!(error),
        }
        self.evidence.set(&step, said);
    }

    /// Asks the person for something, and takes pictures until one ends as `wanted` says. Only that
    /// one is saved, or else the last. A step that isn't seen in time fails the test at its end, so
    /// that the others still run.
    async fn until(
        &mut self,
        step: &str,
        ask: &str,
        mut wanted: impl FnMut(&Result<Captured, OperationError>) -> bool,
    ) -> bool {
        say(&format!("NEEDS YOU: {ask}"));
        let ends = Instant::now() + WAIT;
        loop {
            let started = Instant::now();
            let (taken, picture) = self.shoot(None).await;
            let seen = wanted(&taken);
            if seen || started > ends {
                self.record(step, started, &taken, picture);
                say(&format!(
                    "{step}: {}",
                    if seen { "seen" } else { "NOT SEEN" }
                ));
                if !seen {
                    self.missed.push(step.to_string());
                }
                return seen;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn finish(mut self) {
        self.adapter.shutdown().await;
        let missed = self.missed;
        assert!(missed.is_empty(), "not seen, see the evidence: {missed:?}");
        self.evidence.done();
    }
}

fn aside() -> CameraView {
    CameraView {
        position: [60.0, 45.0, 60.0],
        look_at: [0.0, 5.0, 0.0],
    }
}

fn above() -> CameraView {
    CameraView {
        position: [0.0, 120.0, 0.0],
        look_at: [0.0, 0.0, 0.0],
    }
}

fn same(a: &CameraAt, b: &CameraAt) -> bool {
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
    near(a.position, b.position) && near(a.direction, b.direction)
}

fn apart(a: &CameraAt, b: &CameraAt) -> f64 {
    let squares = a
        .position
        .iter()
        .zip(b.position)
        .map(|(a, b)| (a - b).powi(2));
    squares.sum::<f64>().sqrt()
}

fn failed_with(taken: &Result<Captured, OperationError>, reasons: &[&str]) -> bool {
    let details = taken
        .as_ref()
        .err()
        .and_then(|error| error.details.as_ref());
    let reason = details.and_then(|details| details["reason"].as_str());
    reason.is_some_and(|reason| reasons.contains(&reason))
}

/// Failed because the 3D view was hidden.
fn hidden(taken: &Result<Captured, OperationError>) -> bool {
    failed_with(taken, &["view_hidden", "not_drawing", "blank_picture"])
}

/// From where the person looks, from two other cameras, and cancelled at five moments: each time the
/// camera is back where it was.
async fn in_edit(live: &mut Live) {
    let here = live.take("edit-here", None).await.expect("a picture");
    assert_eq!(here.mode, Mode::Edit);
    assert_eq!(here.camera_after, None, "leave the camera alone meanwhile");
    assert_eq!(here.warnings, [""; 0], "PreRender can be counted in Edit");

    for (step, camera) in [("edit-aside", aside()), ("edit-above", above())] {
        let shot = live.take(step, Some(camera)).await.expect("a picture");
        assert_ne!(shot.picture, here.picture, "{step}: another view");
        let back = live.take("edit-back", None).await.expect("a picture");
        assert!(
            same(&back.camera, &here.camera),
            "{step}: {:?}",
            back.camera
        );
    }

    for wait in [100, 300, 600, 1000, 1500] {
        let request = live.request(Some(aside()));
        let stop = AtomicBool::new(false);
        let stopped = || stop.load(Ordering::Relaxed);
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            stop.store(true, Ordering::Relaxed);
            Instant::now()
        };
        let (taken, asked) = tokio::join!(live.adapter.capture(&request, &stopped), cancel);
        let took = asked.elapsed();
        let step = format!("cancel-{wait}-ms");
        let ended = json!({ "ms": ms(asked), "error": taken.err() });
        live.evidence.set(&step, ended);
        assert!(took < Duration::from_secs(5), "{step}: {took:?}");
        let back = live.take("after-cancel", None).await.expect("a picture");
        assert!(
            same(&back.camera, &here.camera),
            "{step}: {:?}",
            back.camera
        );
    }
}

/// Needs nothing from the person, about a minute.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_capture_in_edit() {
    let mut live = Live::start("live_capture_in_edit").await;
    in_edit(&mut live).await;
    live.finish().await;
}

/// Asks the person for one thing after another: a playtest, a minimised window, a script tab, a
/// moving camera.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_capture_by_hand() {
    let mut live = Live::start("live_capture_by_hand").await;
    let mode = |taken: &Result<Captured, OperationError>, wanted| {
        taken.as_ref().is_ok_and(|shot| shot.mode == wanted)
    };
    let ask = "press Play, then don't touch it";
    let playing = live.until("play", ask, |t| mode(t, Mode::Play)).await;
    if playing {
        in_play(&mut live).await;
    }
    live.until("edit", "press Stop", |t| mode(t, Mode::Edit))
        .await;
    minimised(&mut live, MINIMISE).await;
    let ask = "bring Studio's window back, with the 3D view in front";
    live.until("shown", ask, |t| mode(t, Mode::Edit)).await;
    let ask = "open any script in the fixture, so its tab covers the 3D view";
    live.until("script-tab", ask, hidden).await;
    let ask = "go back to the 3D view's tab";
    live.until("view-again", ask, |t| mode(t, Mode::Edit)).await;
    let ask = "keep turning the camera until told to stop";
    live.until("moving", ask, |t| {
        t.as_ref().is_ok_and(|shot| shot.camera_after.is_some())
    })
    .await;
    // The next test begins at once, and needs a camera that nobody moves.
    let mut last: Option<CameraAt> = None;
    let mut stood_still = 0;
    let ask = "stop turning the camera, and leave Studio alone from now on";
    live.until("still", ask, |taken| {
        let now = taken.as_ref().ok().map(|shot| shot.camera.clone());
        let stands = last.as_ref().zip(now.as_ref());
        let stands = stands.is_some_and(|(last, now)| same(last, now));
        stood_still = if stands { stood_still + 1 } else { 0 };
        last = now;
        stood_still >= 3
    })
    .await;
    live.finish().await;
}

/// Minimised, Studio may go on drawing. Then its picture must be a live one: from a camera that no
/// picture before it was from.
async fn minimised(live: &mut Live, wait: Duration) {
    let before = live.take("before-minimising", None).await;
    let Ok(before) = before else {
        return live.missed.push("a picture before minimising".into());
    };
    say(&format!(
        "NEEDS YOU: minimise Studio's window within {} s, and leave it so until the next line",
        wait.as_secs()
    ));
    tokio::time::sleep(wait).await;
    let taken = live.take("minimised", Some(above())).await;
    let live_picture = taken
        .as_ref()
        .is_ok_and(|shot| shot.picture != before.picture);
    if !live_picture && !hidden(&taken) {
        live.missed.push("minimised".into());
    }
}

/// In a playtest: a picture from another camera is refused, and the player's camera stays.
async fn in_play(live: &mut Live) {
    // The player has landed by then.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let before = live.take("play-here", None).await;
    let aimed = live.take("play-aside", Some(aside())).await;
    let after = live.take("play-back", None).await;
    if !failed_with(&aimed, &["camera_in_playtest"]) {
        live.missed
            .push("another camera refused in the playtest".into());
    }
    let (Ok(before), Ok(after)) = (before, after) else {
        return live.missed.push("a picture in the playtest".into());
    };
    if apart(&before.camera, &after.camera) > 0.5 {
        live.missed.push("the player's camera where it was".into());
    }
}

/// The live check itself, against the fake: runs in CI.
#[tokio::test]
async fn the_check_in_edit_runs_against_the_fake() {
    let folder = tempfile::tempdir().unwrap();
    let adapter = fake_adapter(&["--scenario", "slow_reply_ms=60"]);
    let fake = Some("<studio-id-1>".to_string());
    let mut live = Live::with(adapter, fake, folder.path().into(), "rehearsal").await;
    in_edit(&mut live).await;
    live.finish().await;
    let evidence = std::fs::read_to_string(folder.path().join("rehearsal.json")).unwrap();
    assert!(evidence.contains("capture_stopped"), "{evidence}");
}

/// The live check judges real Studio's pictures as the tool does: the white one it gave with a script
/// tab in front doesn't pass as the view, and one of the fixture place does.
#[tokio::test]
async fn the_live_check_tells_a_hidden_view_from_a_shown_one() {
    let folder = tempfile::tempdir().unwrap();
    for scenario in ["capture=hidden", "capture=hidden_notice"] {
        let adapter = fake_adapter(&["--scenario", scenario]);
        let fake = Some("<studio-id-1>".to_string());
        let mut live = Live::with(adapter, fake, folder.path().into(), "hidden").await;
        let taken = live.take("script-tab", None).await;
        assert!(hidden(&taken), "{scenario}: {taken:?}");
        assert!(folder.path().join("01-script-tab.jpg").exists());
        live.finish().await;
    }

    let adapter = fake_adapter(&["--scenario", "capture=real"]);
    let fake = Some("<studio-id-1>".to_string());
    let mut live = Live::with(adapter, fake, folder.path().into(), "shown").await;
    let taken = live.take("view", None).await;
    assert!(taken.is_ok(), "{taken:?}");
    // That fake gives the same picture from any camera, as a Studio with only an old one would.
    minimised(&mut live, Duration::ZERO).await;
    assert_eq!(live.missed, ["minimised"]);
    live.missed.clear();
    live.finish().await;
}
