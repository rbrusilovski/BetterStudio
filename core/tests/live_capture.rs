//! `studio.capture` on a real Roblox Studio when the daemon is killed while the person's camera is
//! moved (roadmap 2A). Run only as `adapters/studio/tests/LIVE_CAPTURE.md` says, with a
//! `fixture-run-*` copy of the fixture place open: it refuses any other place, and changes nothing
//! but the view's camera. It starts and kills daemons of its own, on an address of its own.

mod support;

use std::time::Duration;

use betterstudio_protocol::{AccessLevel, OperationResult, Status};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

/// How long after it is asked for a capture to kill the daemon: one of these should find the camera
/// moved, however fast the computer is.
const KILL_AFTER: [u64; 9] = [150, 250, 350, 500, 700, 900, 1200, 1600, 2200];

/// The tool's time limit, and a little more.
const LIMIT: Duration = Duration::from_secs(62);

struct Live {
    address: TestAddress,
    project: TempDir,
    daemon: Daemon,
    studio_id: String,
}

impl Live {
    /// Panics with the reason unless a fixture copy is open.
    async fn start() -> Self {
        let address = TestAddress::new();
        let daemon = Daemon::start(&address).await;
        let mut live = Self {
            address,
            project: project_dir(AccessLevel::ReadOnly),
            daemon,
            studio_id: String::new(),
        };
        let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
        live.studio_id = match chosen.filter(|id| !id.is_empty()) {
            Some(id) => id,
            None => {
                let probe = live.ask("studio.probe", json!({})).await;
                let listed = output(&probe)["instances"]["value"].clone();
                let listed = listed.as_array().cloned().unwrap_or_default();
                let [one] = listed.as_slice() else {
                    panic!("open one Studio, or set BETTERSTUDIO_LIVE_STUDIO_ID");
                };
                one["studio_id"].as_str().unwrap().to_string()
            }
        };
        let input = json!({ "studio_id": live.studio_id });
        let probe = live.ask("studio.probe", input).await;
        let place = &output(&probe)["studio"]["value"];
        let is_copy = place["place_name"]
            .as_str()
            .is_some_and(|name| name.starts_with("fixture-run-"));
        assert!(
            is_copy && place["fixture_version"] == "fixture-place/1",
            "refusing: the open place isn't a fixture-run-* copy of the fixture place"
        );
        live
    }

    async fn ask(&self, operation: &str, input: Value) -> OperationResult {
        let agent = connect(&self.address, &self.project, AccessLevel::ReadOnly).await;
        call(&mut agent.unwrap(), operation, input).await
    }

    /// A capture from where the person's camera is, or from `position`: where it says the camera
    /// was, and its warnings.
    async fn capture(&self, position: Option<[f64; 3]>) -> (Value, String) {
        let result = self.ask("studio.capture", self.input(position)).await;
        let warnings: Vec<_> = result.warnings.iter().map(|w| w.message.clone()).collect();
        let camera = output(&result)["answer"]["camera"].clone();
        (camera, warnings.join(" "))
    }

    fn input(&self, position: Option<[f64; 3]>) -> Value {
        let mut input = json!({ "studio_id": self.studio_id });
        if let Some(position) = position {
            input["camera"] = json!({ "position": position, "look_at": [0, 5, 0] });
        }
        input
    }

    /// Kills the daemon `after` it was asked for a picture from another camera, and starts a new one.
    async fn kill(&mut self, after: Duration) {
        let agent = connect(&self.address, &self.project, AccessLevel::ReadOnly).await;
        let mut agent = agent.unwrap();
        let input = self.input(Some([60.0, 45.0, 60.0]));
        let request = agent.request("studio.capture", 1, input);
        let lost = tokio::spawn(async move { agent.call(&request).await });
        tokio::time::sleep(after).await;
        self.daemon.kill();
        let _ = lost.await;
        self.daemon = Daemon::start(&self.address).await;
    }
}

/// Whether two answers' cameras are the same, as closely as the tool itself tells.
fn same(a: &Value, b: &Value) -> bool {
    ["position", "direction"].iter().all(|field| {
        let [a, b] = [a, b].map(|camera| camera[*field].as_array().unwrap());
        let mut pairs = a.iter().zip(b);
        a.len() == 3
            && b.len() == 3
            && pairs.all(|(a, b)| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() <= 0.001)
    })
}

fn output(result: &OperationResult) -> &Value {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    result.output.as_ref().unwrap()
}

/// About two minutes, in which nobody may touch Studio.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs live Studio"]
async fn live_capture_after_a_kill() {
    let mut live = Live::start().await;
    let (home, _) = live.capture(None).await;

    // The next daemon's first capture puts it back, and is from another camera itself.
    let mut found = None;
    for after in KILL_AFTER.map(Duration::from_millis) {
        // The daemon is warm, as it was for the captures that were timed.
        live.capture(None).await;
        live.kill(after).await;
        let (_, said) = live.capture(Some([0.0, 90.0, 1.0])).await;
        let (now, _) = live.capture(None).await;
        assert!(
            same(&now, &home),
            "the person's camera, killed after {after:?}: {now}, not {home}"
        );
        if said.contains("had left the camera moved") {
            eprintln!("\n[live] killed after {after:?}, with the camera moved: {said}");
            found = Some(after);
            break;
        }
    }
    let after = found.expect("inconclusive: no kill came while the camera was moved; run it again");

    // With no other capture, Studio does it by itself.
    for _ in 0..5 {
        live.capture(None).await;
        live.kill(after).await;
        eprintln!("[live] waiting {LIMIT:?} for Studio to put the camera back by itself");
        tokio::time::sleep(LIMIT).await;
        let (now, said) = live.capture(None).await;
        assert!(same(&now, &home), "the person's camera: {now}, not {home}");
        assert!(
            !said.contains("This one put it back"),
            "Studio didn't put the camera back by itself: only the next capture did"
        );
        if said.contains("Studio has put it back") {
            return eprintln!("[live] {said}");
        }
    }
    panic!("inconclusive: no kill came while the camera was moved; run it again");
}
