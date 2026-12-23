//! `rig.inspect` on a real Roblox Studio (roadmap 2A): the test rigs of `fixtures/rigs/`, built in a
//! `fixture-run-*` copy as `LIVE_RIG.md` says, against their expected files. The shared guard refuses
//! any other place. It only reads. Each test writes `<test>.json` to `BETTERSTUDIO_EVIDENCE_DIR`.

#[path = "../../../toolkit/src/rig/tests/expected.rs"]
mod expected;
#[allow(dead_code)]
mod live_common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::rig::{RigRead, RigRequest};
use betterstudio_toolkit::rig::Rig;
use expected::{differences, expected};
use live_common::{Evidence, choose_fixture, fake_adapter, ms, say};
use serde_json::{Value, json};

struct Live {
    adapter: StudioAdapter,
    studio_id: String,
    evidence: Evidence,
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
            evidence: Evidence::new(folder, test, ids),
        }
    }

    async fn read(&mut self, name: &str, path: &str) -> (RigRead, Rig) {
        let request = RigRequest {
            studio_id: self.studio_id.clone(),
            path: path.into(),
        };
        let started = Instant::now();
        let read = self.adapter.inspect_rig(&request, &|| false).await;
        let read = read.and_then(|read| Ok((read.judge(&request)?, read)));
        let said = match &read {
            Ok((rig, read)) => {
                json!({ "ms": ms(started), "playtest": read.in_playtest, "rig": rig })
            }
            Err(error) => json!({ "ms": ms(started), "error": error }),
        };
        self.evidence.set(name, said);
        let read = read.map(|(rig, read)| (read, rig));
        read.unwrap_or_else(|e| panic!("{name}: {e:?}. Are the test rigs built (LIVE_RIG.md)?"))
    }

    /// Reads every test rig, and gives what isn't as its expected file says.
    async fn all(&mut self, step: &str) -> Vec<String> {
        let mut rigs: Vec<(String, String, Value)> = Vec::new();
        let path = |of: &Value| of["path"].as_str().unwrap().to_string();
        for name in ["character", "machine", "crate", "folder"] {
            let expected = expected(name);
            rigs.push((name.into(), path(&expected), expected));
        }
        let broken = expected("broken");
        for (fault, faults) in broken["rigs"].as_object().unwrap() {
            let path = format!("{}.{fault}", path(&broken));
            rigs.push((format!("broken-{fault}"), path, faults.clone()));
        }
        let mut wrong = Vec::new();
        for (name, path, expected) in rigs {
            let (_, rig) = self.read(&format!("{step}-{name}"), &path).await;
            let found = differences(&json!(rig), &expected);
            say(&format!("{step} {name}: {} differences", found.len()));
            wrong.extend(found.into_iter().map(|d| format!("{step} {name}: {d}")));
        }
        wrong
    }

    async fn finish(mut self) {
        self.adapter.shutdown().await;
        self.evidence.done();
    }
}

#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_rig_matches_the_expected_files() {
    let mut live = Live::start("live_rig_matches_the_expected_files").await;
    let wrong = live.all("edit").await;
    live.finish().await;
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// During a playtest it must still read the place as it is edited.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_rig_during_a_playtest() {
    let mut live = Live::start("live_rig_during_a_playtest").await;
    say("NEEDS YOU: press Play, then don't touch it");
    let ends = Instant::now() + Duration::from_secs(90);
    let machine = expected("machine")["path"].as_str().unwrap().to_string();
    while !live.read("waiting", &machine).await.0.in_playtest {
        assert!(Instant::now() < ends, "no playtest seen");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    // A starting playtest answers nobody for a moment.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let wrong = live.all("play").await;
    say("you can press Stop");
    live.finish().await;
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The live check itself, against the fake: runs in CI.
#[tokio::test]
async fn the_check_runs_against_the_fake() {
    let folder = tempfile::tempdir().unwrap();
    let adapter = fake_adapter(&["--scenario", "normal"]);
    let fake = Some("<studio-id-1>".to_string());
    let mut live = Live::with(adapter, fake, folder.path().into(), "rehearsal").await;
    assert_eq!(live.all("fake").await, [""; 0]);
    live.finish().await;
}
