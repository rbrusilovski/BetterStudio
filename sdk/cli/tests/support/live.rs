//! What the CLI's tests on a real Studio share (`core/LIVE.md`, `sdk/cli/LIVE-LOOP.md`): which
//! window they may use, and a folder connected to it.
//!
//! They work only in a `fixture-run-*` copy of the fixture place (decision 0001 R28). The window is
//! picked from the list BetterStudio gives, which touches none of them, so another place that is
//! open is never probed, read or changed. Nothing here saves, opens or closes a place.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::{Env, LOGIC_SCRIPT, ROUND_TRIP, Run, Started, arg};

const COPY_PREFIX: &str = "fixture-run-";
const MARKER: &str = "fixture-place/1";

/// A daemon on the real Studio and the fixture copy to use there. Stops the daemon when dropped.
pub struct Live<'a> {
    pub env: &'a Env,
    pub studio_id: String,
    _daemon: Started<'a>,
}

impl<'a> Live<'a> {
    /// Finds the fixture copy: the window `BETTERSTUDIO_LIVE_STUDIO_ID` names, or the only one with
    /// a `fixture-run-*` place. Panics with the reason when there is none to use.
    pub fn start(env: &'a Env) -> Self {
        let daemon = Started::new(env);
        let folder = tempfile::tempdir().unwrap();
        // Without `--studio` this only lists the open Studios, and stops there.
        let listed = env.cli(&[
            "connect",
            "--init",
            "--json",
            "--project",
            &arg(folder.path()),
        ]);
        let report = listed.json();
        assert_eq!(listed.code, 2, "live test guard: {}", report["error"]);
        let copy = |s: &&Value| {
            let name = s["name"].as_str();
            name.is_some_and(|name| name.starts_with(COPY_PREFIX))
        };
        let studios = report["studios"].as_array().unwrap();
        let copies: Vec<&Value> = studios.iter().filter(copy).collect();
        let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
        let studio = match chosen.filter(|id| !id.is_empty()) {
            Some(id) => copies.iter().find(|s| s["studio_id"] == *id).copied(),
            None if copies.len() == 1 => Some(copies[0]),
            None => None,
        };
        let studio = studio.unwrap_or_else(|| {
            panic!(
                "live test guard: open one {COPY_PREFIX}* copy of the fixture place, or name its \
                 window in BETTERSTUDIO_LIVE_STUDIO_ID; {} such copies are open",
                copies.len()
            )
        });
        Self {
            env,
            studio_id: studio["studio_id"].as_str().unwrap().to_string(),
            _daemon: daemon,
        }
    }

    /// A new folder connected to the fixture copy, as each agent has one of its own.
    pub fn project(&self) -> TempDir {
        let folder = tempfile::tempdir().unwrap();
        self.connect(folder.path());
        folder
    }

    /// Connects `folder` to the fixture copy, and checks that it is one by what is in it.
    pub fn connect(&self, folder: &Path) {
        let run = self.env.cli(&[
            "connect",
            "--init",
            "--json",
            "--studio",
            &self.studio_id,
            "--project",
            &arg(folder),
        ]);
        assert_eq!(run.code, 0, "{run:?}");
        let studio = json!({ "studio_id": self.studio_id });
        let probe = self.op(folder, "studio.probe", studio, None).json();
        let place = &probe["output"]["studio"]["value"];
        assert_eq!(place["fixture_version"], MARKER, "live test guard: {probe}");
    }

    /// The folder `BETTERSTUDIO_LIVE_PROJECT` names, whose door script a sync tool that a person
    /// started carries into the fixture copy (`LIVE-LOOP.md`, "Before you start"), connected.
    pub fn synced(&self) -> Synced {
        let folder = std::env::var_os("BETTERSTUDIO_LIVE_PROJECT");
        let folder = PathBuf::from(folder.expect(
            "live test guard: name the folder whose door script is synced into the copy in \
             BETTERSTUDIO_LIVE_PROJECT",
        ));
        self.connect(&folder);
        let script = folder.join(LOGIC_SCRIPT);
        let own = std::fs::read_to_string(&script).unwrap();
        let synced = Synced { folder, own };
        self.wait_for_sync(&synced);
        synced
    }

    /// Waits until the sync tool has carried the door script into Studio.
    pub fn wait_for_sync(&self, synced: &Synced) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let check = self
                .op(&synced.folder, "sync.check", json!({}), None)
                .json();
            let files = check["output"]["files"].as_array().unwrap();
            let script = files.iter().find(|f| f["path"] == LOGIC_SCRIPT);
            if script.is_some_and(|f| f["state"] == "integrated") {
                return;
            }
            assert!(Instant::now() < deadline, "is the sync tool on? {check:#}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Runs `operation` as one CLI command, which is an agent of its own to the daemon.
    pub fn op(&self, folder: &Path, operation: &str, input: Value, revision: Option<&str>) -> Run {
        let (input, folder) = (input.to_string(), arg(folder));
        let mut args = vec!["op", "run", operation, "--write", "--json"];
        args.extend(["--input", &input, "--project", &folder]);
        if let Some(revision) = revision {
            args.extend(["--expected-revision", revision]);
        }
        self.env.cli(&args)
    }

    /// Reads RoundTrip: `studio.read`'s output.
    pub fn read(&self, folder: &Path) -> Value {
        let run = self.op(folder, "studio.read", json!({ "path": ROUND_TRIP }), None);
        assert_eq!(run.code, 0, "{run:?}");
        run.json()["output"].clone()
    }

    /// Sets properties of RoundTrip.
    pub fn set(&self, folder: &Path, properties: Value, revision: Option<&str>) -> Run {
        let input = json!({ "path": ROUND_TRIP, "properties": properties });
        self.op(folder, "studio.set_properties", input, revision)
    }

    /// Puts what these tests change of RoundTrip back to the fixture's own values. Returns the read
    /// after it.
    pub fn reset(&self, folder: &Path) -> Value {
        self.read(folder);
        let own = json!({ "Transparency": 0, "Reflectance": 0, "MaterialVariant": "" });
        let run = self.set(folder, own, None);
        assert_eq!(run.code, 0, "{run:?}");
        self.read(folder)
    }
}

/// A folder with the door script in it, synced into the fixture copy. Puts the script's text back
/// when dropped.
pub struct Synced {
    pub folder: PathBuf,
    /// The script's text as the test found it.
    pub own: String,
}

impl Synced {
    pub fn text(&self) -> String {
        std::fs::read_to_string(self.folder.join(LOGIC_SCRIPT)).unwrap()
    }

    /// Writes the script as a person's editor does.
    pub fn save(&self, text: &str) {
        std::fs::write(self.folder.join(LOGIC_SCRIPT), text).unwrap();
    }
}

impl Drop for Synced {
    fn drop(&mut self) {
        if self.text() != self.own {
            self.save(&self.own);
        }
    }
}
