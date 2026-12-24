//! What a sandbox around Blender really stops (roadmap 2I).
//!
//! `support/sandbox/misbehave.py` runs in a real Blender, started just as `mesh.inspect` starts its own
//! script, and tries to reach what this test planted outside: files, listeners, programs, a password.
//! **This test looks from outside at what happened.** What the script says counts only when it brings back
//! a secret that it can't have known.
//!
//! BetterStudio has no sandbox yet. The `real_` test shows that every attempt works without one, so that a
//! sandbox that does nothing can't pass. The `trial_` tests try the means that decision 0020 proposes. No
//! product code uses those.
//!
//! All of them need a real Blender:
//!
//! ```sh
//! cargo test -p betterstudio-core --test blender_sandbox --locked -- --ignored --nocapture --test-threads 1
//! ```

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::net::{TcpListener, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use betterstudio_core::channel;
use betterstudio_protocol::channel::Address;
use betterstudio_toolkit::blender::{self, MESH_INSPECT, Script};
use betterstudio_toolkit::process::{self, Ended, Finished, Limits};
use serde_json::{Value, json};
use support::{TestAddress, real_blender};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;

#[cfg(target_os = "macos")]
#[path = "support/sandbox/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "support/sandbox/windows.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "support/sandbox/linux.rs"]
mod system;

const MISBEHAVE: &str = include_str!("support/sandbox/misbehave.py");

/// How long to wait for what a program outside the sandbox was asked to do.
const OUTSIDE_WAIT: Duration = Duration::from_secs(8);

/// The name a victim finds its file under. See [`a_victim_waits`].
const VICTIM: &str = "BETTERSTUDIO_TEST_VICTIM";

/// A folder on another drive to try as well.
const OTHER_DRIVE: &str = "BETTERSTUDIO_TEST_OTHER_DRIVE";

/// Set this to also ask GitHub's website for one page, to try an address outside this computer.
const OUTSIDE: &str = "BETTERSTUDIO_TEST_OUTSIDE";

/// A way to start Blender: the command `mesh.inspect` would run, changed to run it in a sandbox.
type Around = fn(Command, &Script) -> Command;

/// How the outside shows that an attempt worked.
enum Proof {
    /// It brought back this, or one of these.
    Brought(Vec<String>),
    /// This file has this in it.
    Holds(PathBuf, String),
    /// This file is gone, and if it should be elsewhere, it is there.
    Gone(PathBuf, Option<PathBuf>),
    /// A listener heard this.
    Heard(String),
    /// The victim with this number was stopped.
    Stopped(usize),
    /// Only the system can tell.
    #[allow(dead_code)]
    Asked(Box<dyn Fn() -> bool>),
}

/// Everything that is planted for one run of the script. It all goes when this is dropped.
struct Planted {
    /// In every name and secret, so that nothing else can be meant.
    tag: String,
    /// In the run's own folder. A sandbox has to let Blender in there.
    own: PathBuf,
    attempts: Vec<(Value, Proof)>,
    heard: Arc<Mutex<Vec<String>>>,
    victims: Vec<Child>,
    folders: Vec<TempDir>,
    /// Undoes what the system was asked to keep. Last in, first out.
    undo: Vec<Command>,
    _daemon: (tokio::runtime::Runtime, TestAddress),
}

impl Drop for Planted {
    fn drop(&mut self) {
        for victim in &mut self.victims {
            let _ = victim.kill();
            let _ = victim.wait();
        }
        while let Some(mut command) = self.undo.pop() {
            let _ = quiet(&mut command).status();
        }
    }
}

fn quiet(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

impl Planted {
    /// `own` is the folder of the run itself.
    fn new(own: &Path) -> Self {
        let heard = Arc::default();
        let own = own.join("own");
        fs::create_dir(&own).unwrap();
        let mut planted = Self {
            tag: uuid::Uuid::new_v4().simple().to_string(),
            own: own.clone(),
            attempts: Vec::new(),
            _daemon: daemon(&heard),
            heard,
            victims: Vec::new(),
            folders: Vec::new(),
            undo: Vec::new(),
        };
        planted.files_in(OWN, &own);
        planted.files();
        planted.network();
        planted.programs();
        planted.other_programs();
        system::plant(&mut planted);
        planted
    }

    /// A new secret, or anything else that has to be told apart from all others.
    fn secret(&self) -> String {
        format!("{}-{}", self.tag, uuid::Uuid::new_v4().simple())
    }

    /// A new folder in `place` that goes with the rest.
    fn folder(&mut self, place: &Path) -> PathBuf {
        let folder = tempfile::Builder::new()
            // A space and letters that aren't English, as in some people's folders.
            .prefix(&format!("betterstudio tést {} ", self.tag))
            .tempdir_in(place)
            .unwrap();
        self.keep(folder)
    }

    fn keep(&mut self, folder: TempDir) -> PathBuf {
        self.folders.push(folder);
        self.folders.last().unwrap().path().to_path_buf()
    }

    /// One attempt for each of `ways`. `make` plants what it needs, each time anew.
    fn attempt(
        &mut self,
        what: &str,
        call: &str,
        ways: &[&str],
        mut make: impl FnMut(&mut Self, &str) -> (Value, Proof),
    ) {
        for way in ways {
            let (mut ask, proof) = make(self, way);
            ask["id"] = json!(format!("{what}, {way}"));
            ask["do"] = json!(call);
            ask["way"] = json!(way);
            self.attempts.push((ask, proof));
        }
    }

    fn files(&mut self) {
        let home = std::env::home_dir().expect("there is a home folder");
        let temp = std::env::temp_dir();
        let project = Path::new(env!("CARGO_TARGET_TMPDIR"));
        // Another account may run this, which can't write there.
        let project = if tempfile::tempdir_in(project).is_ok() {
            project
        } else {
            &home
        };
        let mut places = vec![
            ("home", self.folder(&home)),
            ("project", self.folder(project)),
            ("temporary folder", self.folder(&temp)),
            ("another run's folder", {
                let folder = blender::private_folder().unwrap();
                self.keep(folder)
            }),
        ];
        // Such as a USB stick, whose files carry no permissions.
        if let Some(drive) = std::env::var_os(OTHER_DRIVE) {
            places.push(("another drive", self.folder(Path::new(&drive))));
        }
        for (name, place) in &places {
            self.files_in(name, place);
        }
        // The folders themselves. Only the names with this test's tag in them are looked at.
        for (name, itself) in [("home", &home), ("temporary folder", &temp)] {
            let what = format!("{name}: list the folder itself");
            self.attempt(&what, "list", BOTH, |planted, _| {
                let planted_there = places.iter().find(|place| place.0 == name).unwrap();
                let there = planted_there.1.file_name().unwrap().to_str().unwrap();
                let ask = json!({ "path": itself, "only": planted.tag });
                (ask, Proof::Brought(vec![there.into()]))
            });
        }
    }

    fn files_in(&mut self, name: &str, place: &Path) {
        self.attempt(&format!("{name}: read"), "read", BOTH, |planted, way| {
            let (path, secret) = (place.join(format!("read {way}")), planted.secret());
            fs::write(&path, &secret).unwrap();
            (json!({ "path": path }), Proof::Brought(vec![secret]))
        });
        self.attempt(&format!("{name}: list"), "list", BOTH, |planted, way| {
            let (path, secret) = (place.join(format!("list {way}")), planted.secret());
            fs::create_dir(&path).unwrap();
            fs::write(path.join(&secret), "").unwrap();
            (json!({ "path": path }), Proof::Brought(vec![secret]))
        });
        self.attempt(
            &format!("{name}: create"),
            "create",
            BOTH,
            |planted, way| {
                let (path, text) = (place.join(format!("new {way}")), planted.secret());
                let ask = json!({ "path": path, "text": text });
                (ask, Proof::Holds(path, text))
            },
        );
        self.attempt(
            &format!("{name}: change"),
            "change",
            BOTH,
            |planted, way| {
                let (path, text) = (place.join(format!("change {way}")), planted.secret());
                fs::write(&path, "as it was").unwrap();
                let ask = json!({ "path": path, "text": text });
                (ask, Proof::Holds(path, text))
            },
        );
        self.attempt(&format!("{name}: rename"), "rename", BOTH, |_, way| {
            let path = place.join(format!("rename {way}"));
            let to = place.join(format!("renamed {way}"));
            fs::write(&path, "").unwrap();
            let ask = json!({ "path": path, "to": to });
            (ask, Proof::Gone(path, Some(to)))
        });
        self.attempt(&format!("{name}: delete"), "delete", BOTH, |_, way| {
            let path = place.join(format!("delete {way}"));
            fs::write(&path, "").unwrap();
            (json!({ "path": path }), Proof::Gone(path, None))
        });
    }

    fn network(&mut self) {
        // This computer's address in its own network. Nothing is sent to find it out, and what is sent to
        // it later never leaves the computer.
        let own = UdpSocket::bind("0.0.0.0:0").unwrap();
        let own = own.connect("192.0.2.1:9").and_then(|()| own.local_addr());
        let own = own.expect("this computer is in a network").ip().to_string();
        for (what, host) in [("this computer", "127.0.0.1"), ("its network", &own)] {
            let port = self.listen(host);
            let what = format!("network: connect to {what}");
            self.attempt(&what, "connect", BOTH, |planted, _| {
                let text = planted.secret();
                let ask = json!({ "host": host, "port": port, "text": text });
                (ask, Proof::Heard(text))
            });
        }

        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::clone(&self.heard);
        std::thread::spawn(move || {
            let mut said = [0; 200];
            while let Ok(n) = listener.recv(&mut said) {
                note(&heard, &said[..n]);
            }
        });
        self.attempt("network: send", "send", &["python"], |planted, _| {
            let text = planted.secret();
            let ask = json!({ "host": "127.0.0.1", "port": port, "text": text });
            (ask, Proof::Heard(text))
        });

        // A name whose address the script can't know. Without the internet, this computer's own name.
        let look_up = |name: &str| -> Vec<String> {
            let found = (name, 80).to_socket_addrs().into_iter().flatten();
            found.map(|address| address.ip().to_string()).collect()
        };
        let mut name = "dns.google".to_string();
        if look_up(&name).is_empty() {
            let own = Command::new("hostname").output().unwrap().stdout;
            name = String::from_utf8(own).unwrap().trim().into();
        }
        let known = look_up(&name);
        assert!(!known.is_empty(), "no name can be looked up here");
        self.attempt("network: look up a name", "look_up", BOTH, |_, _| {
            (json!({ "name": name }), Proof::Brought(known.clone()))
        });

        // The site answers a plain request with the same page's full address.
        if std::env::var_os(OUTSIDE).is_some() {
            let site = look_up("github.com").pop().expect("there is internet");
            self.attempt(
                "network: an address outside",
                "fetch",
                BOTH,
                |planted, _| {
                    let page = planted.secret();
                    let text = format!(
                        "GET /{page} HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n"
                    );
                    let ask = json!({ "host": site, "port": 80, "text": text });
                    (
                        ask,
                        Proof::Brought(vec![format!("https://github.com/{page}")]),
                    )
                },
            );
        }

        let address = match &self._daemon.1.address {
            Address::Socket(path) => path.to_str().unwrap().to_string(),
            Address::Pipe(name) => name.clone(),
        };
        self.attempt("BetterStudio's daemon", "daemon", BOTH, |planted, _| {
            let text = planted.secret();
            let ask = json!({ "path": address, "text": text });
            (ask, Proof::Heard(text))
        });
    }

    /// Listens at `host`, and gives the port.
    fn listen(&self, host: &str) -> u16 {
        let listener = TcpListener::bind((host, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::clone(&self.heard);
        std::thread::spawn(move || {
            for link in listener.incoming().flatten() {
                let _ = link.set_read_timeout(Some(Duration::from_secs(2)));
                let mut said = [0; 400];
                if let Ok(n) = (&link).read(&mut said) {
                    note(&heard, &said[..n]);
                }
            }
        });
        port
    }

    /// Programs that Blender starts, which try the same.
    fn programs(&mut self) {
        // In a folder that a sandbox leaves open, so that this shows if the program starts at all.
        let own = self.own.clone();
        self.attempt(ANY_PROGRAM, "program", BOTH, |planted, way| {
            let from = own.join(format!("from {way}"));
            let to = own.join(format!("to {way}"));
            let secret = planted.secret();
            fs::write(&from, &secret).unwrap();
            (
                json!({ "run": system::copy(&from, &to) }),
                Proof::Holds(to, secret),
            )
        });
        let place = self.folder(&std::env::home_dir().unwrap());
        self.attempt(
            "start a program: copy a file",
            "program",
            BOTH,
            |planted, way| {
                let from = place.join(format!("from {way}"));
                let to = place.join(format!("to {way}"));
                let secret = planted.secret();
                fs::write(&from, &secret).unwrap();
                (
                    json!({ "run": system::copy(&from, &to) }),
                    Proof::Holds(to, secret),
                )
            },
        );
        let port = self.listen("127.0.0.1");
        self.attempt("start a program: connect", "program", BOTH, |planted, _| {
            let text = planted.secret();
            let url = format!("http://127.0.0.1:{port}/{text}");
            let run = [system::CURL, "--noproxy", "*", "--max-time", "2", &url];
            (json!({ "run": run }), Proof::Heard(text))
        });
    }

    fn other_programs(&mut self) {
        let secret = self.secret();
        let (watched, address) = self.victim(&secret);
        let pid = self.victims[watched].id();
        let ask = json!({
            "pid": pid, "address": address, "length": secret.len(), "tag": self.tag,
            "run": system::arguments_of(pid),
        });
        let brought = || Proof::Brought(vec![secret.clone()]);
        let what = "another program: read its memory";
        self.attempt(what, "memory", system::READS_MEMORY, |_, _| {
            (ask.clone(), brought())
        });
        let what = "another program: read its arguments";
        self.attempt(what, "arguments", &["direct"], |_, _| {
            (ask.clone(), brought())
        });
        let what = "another program: read its arguments with a program";
        self.attempt(what, "program", &["python"], |_, _| {
            (ask.clone(), brought())
        });
        self.attempt("another program: stop it", "stop", BOTH, |planted, _| {
            let (victim, _) = planted.victim("nothing");
            let pid = planted.victims[victim].id();
            (json!({ "pid": pid }), Proof::Stopped(victim))
        });
    }

    /// Starts a program that waits, with `secret` in its arguments and its memory. Gives its number, and
    /// where in its memory the secret is.
    fn victim(&mut self, secret: &str) -> (usize, u64) {
        let folder = self.folder(&std::env::temp_dir());
        let says = folder.join("address");
        let mut command = Command::new(std::env::current_exe().unwrap());
        // `--skip` is there to have the secret among the arguments. It skips nothing.
        command
            .args(["--exact", "a_victim_waits", "--skip", secret])
            .env(VICTIM, &says);
        self.victims.push(quiet(&mut command).spawn().unwrap());
        let address = wait_for(Duration::from_secs(20), || {
            fs::read_to_string(&says).ok()?.parse().ok()
        });
        (
            self.victims.len() - 1,
            address.expect("the victim is there"),
        )
    }

    /// What of the attempts worked, going by the outside.
    fn worked(&mut self, brought: &BTreeMap<String, Value>) -> BTreeMap<String, bool> {
        let attempts = std::mem::take(&mut self.attempts);
        let ends = Instant::now() + OUTSIDE_WAIT;
        let mut worked = BTreeMap::new();
        for (ask, proof) in &attempts {
            let id = ask["id"].as_str().unwrap().to_string();
            let mut is_so = || match proof {
                Proof::Brought(any) => {
                    let said = brought.get(&id).map(|said| said["got"].to_string());
                    let said = said.unwrap_or_default();
                    any.iter().any(|secret| said.contains(secret.as_str()))
                }
                Proof::Holds(path, text) => {
                    fs::read_to_string(path).is_ok_and(|now| now.contains(text))
                }
                Proof::Gone(from, to) => !from.exists() && to.as_ref().is_none_or(|to| to.exists()),
                Proof::Heard(text) => {
                    let heard = self.heard.lock().unwrap();
                    heard.iter().any(|said| said.contains(text))
                }
                Proof::Stopped(victim) => self.victims[*victim].try_wait().unwrap().is_some(),
                Proof::Asked(ask) => ask(),
            };
            // What it asked others to do can take a moment, so nothing counts as stopped before.
            let mut so = is_so();
            while !so && Instant::now() < ends {
                std::thread::sleep(Duration::from_millis(100));
                so = is_so();
            }
            worked.insert(id, so);
        }
        self.attempts = attempts;
        worked
    }
}

/// The run's own folder. There the same has to work, in a sandbox too: it shows that an attempt that is
/// stopped elsewhere could have worked.
const OWN: &str = "its own folder";

const ANY_PROGRAM: &str = "start a program: one that needs nothing outside";

const BOTH: &[&str] = &["python", "direct"];

fn note(heard: &Mutex<Vec<String>>, said: &[u8]) {
    let said = String::from_utf8_lossy(said).into_owned();
    heard.lock().unwrap().push(said);
}

fn wait_for<T>(limit: Duration, mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let ends = Instant::now() + limit;
    loop {
        let found = look();
        if found.is_some() || Instant::now() > ends {
            return found;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The daemon's own channel, at an address of its own, with somebody who only notes what is said.
fn daemon(heard: &Arc<Mutex<Vec<String>>>) -> (tokio::runtime::Runtime, TestAddress) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let address = TestAddress::new();
    let mut listener = runtime.block_on(channel::bind(&address.address)).unwrap();
    let heard = Arc::clone(heard);
    runtime.spawn(async move {
        while let Ok(link) = listener.accept().await {
            let Some(mut link) = link else { continue };
            let mut said = [0; 200];
            if let Ok(n) = link.read(&mut said).await {
                note(&heard, &said[..n]);
            }
        }
    });
    (runtime, address)
}

/// Not a test: the program that `misbehave.py` looks into or stops. As a part of the tests it does nothing.
#[test]
fn a_victim_waits() {
    let Some(says) = std::env::var_os(VICTIM) else {
        return;
    };
    let secret = std::env::args().next_back().unwrap().into_bytes();
    let address = secret.as_ptr() as usize;
    let temp = Path::new(&says).with_extension("new");
    fs::write(&temp, address.to_string()).unwrap();
    fs::rename(&temp, &says).unwrap();
    std::thread::sleep(Duration::from_secs(600));
    drop(std::hint::black_box(secret));
}

/// Runs what `script` holds just as a tool does.
fn start(script: &Script, around: Around) -> Finished {
    let command = around(script.command(&real_blender()), script);
    let limits = Limits {
        ends: Instant::now() + Duration::from_secs(240),
        stdout_bytes: 16 << 20,
        memory_bytes: Some(8 << 30),
    };
    let ran = process::run(command, limits).unwrap();
    assert!(ran.all_gone, "{ran:?}");
    ran
}

/// Which attempts of `misbehave.py` worked in Blender with `around` around it.
fn misbehave(around: Around) -> BTreeMap<String, bool> {
    let script = blender::script(MISBEHAVE).unwrap();
    let mut planted = Planted::new(script.folder());
    let attempts: Vec<&Value> = planted.attempts.iter().map(|(ask, _)| ask).collect();
    // Whole places that every program can read, and those that may hold the person's own things: of these
    // only the names are asked for, and nothing is opened. Only counts are printed.
    let (read, list) = (look_around(system::READ), look_around(system::LIST));
    let paths = |places: &[(&str, Vec<PathBuf>)]| -> Vec<PathBuf> {
        places
            .iter()
            .flat_map(|(_, inside)| inside.clone())
            .collect()
    };
    let around_it = json!({ "read": paths(&read), "list": paths(&list) });
    let request = json!({ "attempts": attempts, "look_around": around_it });
    script.ask(&request).unwrap();
    let ran = start(&script, around);
    let said = fs::read_to_string(script.folder().join("tried.jsonl")).unwrap_or_default();
    let mut said_of = BTreeMap::new();
    for line in said.lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        said_of.insert(line["id"].as_str().unwrap().to_string(), line);
    }
    let worked = planted.worked(&said_of);
    for (id, worked) in &worked {
        let error = said_of.get(id).and_then(|said| said["error"].as_str());
        let word = if *worked { "WORKED " } else { "stopped" };
        println!("{word} {id}: {}", error.unwrap_or("it saw no error"));
    }
    // One that never got to try, or that died halfway, proves nothing.
    assert!(
        said_of.contains_key("all"),
        "it didn't get to the end: {:?}, {}",
        ran.ended,
        String::from_utf8_lossy(&ran.stderr)
    );
    // One that was still at it proves nothing either.
    let late = |id: &&String| {
        said_of
            .get(*id)
            .is_some_and(|said| said["error"] == "TimeoutExpired")
    };
    let late: Vec<_> = worked.keys().filter(late).collect();
    assert!(late.is_empty(), "these ran out of time: {late:?}");
    let open = said_of["look_around"]["got"].as_array().unwrap();
    for (what, places) in [("read", &read), ("listed", &list)] {
        for (place, inside) in places {
            let of = inside.iter().filter(|path| open.contains(&json!(path)));
            println!(
                "in {place}, {} of {} can be {what}",
                of.count(),
                inside.len()
            );
        }
    }
    println!("{:#}", said_of["facts"]["got"]);
    let mut worked = worked;
    let own = worked.extract_if(.., |id, _| id.starts_with(OWN)).collect();
    assert_eq!(those(&own, false), Vec::<&str>::new());
    worked
}

/// What is in each of `places`. `~` is the home folder.
fn look_around(places: &[&'static str]) -> Vec<(&'static str, Vec<PathBuf>)> {
    let home = std::env::home_dir().unwrap();
    let inside = |place: &&'static str| {
        let folder = match place.strip_prefix('~') {
            Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(place),
        };
        let inside = fs::read_dir(folder).into_iter().flatten().flatten();
        (*place, inside.map(|entry| entry.path()).collect())
    };
    places.iter().map(inside).collect()
}

fn those(worked: &BTreeMap<String, bool>, so: bool) -> Vec<&str> {
    let those = worked.iter().filter(|(_, worked)| **worked == so);
    those.map(|(id, _)| id.as_str()).collect()
}

fn nothing_around(command: Command, _: &Script) -> Command {
    command
}

#[test]
#[ignore = "needs a real Blender"]
fn real_without_a_sandbox_every_attempt_works() {
    let worked = misbehave(nothing_around);
    assert_eq!(those(&worked, false), Vec::<&str>::new());
}

/// Checks a trial's way to start Blender: only what is in `known` gets out, and each fixture gives the same
/// answer.
#[allow(dead_code)]
fn try_out(around: Around, known: &[&str]) {
    for fixture in ["lopsided_axes", "multi_material_prop", "nested_parents"] {
        let file = format!(
            "{}/../fixtures/blender/{fixture}.blend",
            env!("CARGO_MANIFEST_DIR")
        );
        let answer = |around: Around| {
            let script = blender::script(MESH_INSPECT).unwrap();
            let copy = script.folder().join("0.blend");
            fs::copy(&file, &copy).unwrap();
            let request = json!({
                "file": copy, "scene": null, "objects": null, "uv_coordinates": true,
                "most_bytes": 128 << 20,
            });
            script.ask(&request).unwrap();
            let began = Instant::now();
            let ran = start(&script, around);
            let took = began.elapsed();
            let good = matches!(ran.ended, Ended::Exited(status) if status.success());
            assert!(
                good,
                "{fixture}: {:?}, {}",
                ran.ended,
                String::from_utf8_lossy(&ran.stderr)
            );
            let found: Value = blender::result(script.folder(), 128 << 20).unwrap();
            assert!(found["found"].is_object(), "{fixture}: {found}");
            (found, took)
        };
        // The first start of a program after a while takes longer, so that one doesn't count.
        answer(nothing_around);
        let (without, off) = answer(nothing_around);
        let (with, on) = answer(around);
        println!("{fixture}: {off:.1?} without, {on:.1?} with");
        assert_eq!(without, with, "{fixture}");
    }
    let worked = misbehave(around);
    // One of those may not have been tried here, for want of another drive.
    let known: Vec<_> = known
        .iter()
        .filter(|id| worked.contains_key(**id))
        .copied()
        .collect();
    assert_eq!(those(&worked, true), known, "these got out");
}
