//! BetterStudio can't upload (roadmap 2E): nothing it runs in Studio, no Studio tool it can call and
//! nothing it is built from puts anything on Roblox. These lists are closed on purpose. Adding to one
//! means that somebody looked at what the new thing does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use betterstudio_adapter_studio::tools::{EXCLUDED, StudioTool};

/// The Studio services the templates may use.
const SERVICES: [&str; 8] = [
    "AssetService",
    "ChangeHistoryService",
    "EncodingService",
    "HttpService",
    "LogService",
    "ReplicatedStorage",
    "RunService",
    "ServerStorage",
];

/// The services that `capture.luau` alone may use, each at one place and only to read this.
const CAPTURE_READS: [(&str, &str); 3] = [
    (
        "GuiService",
        "game:GetService(\"GuiService\"):GetGuiInset()",
    ),
    (
        "Players",
        "walk(game:GetService(\"Players\").LocalPlayer.PlayerGui)",
    ),
    (
        "Stats",
        "return game:GetService(\"Stats\").UI2DTriangleCount\n",
    ),
];

/// What the templates may call on `AssetService`: each makes something in Studio's memory. What
/// uploads there (`CreateAssetAsync`, `CreateAssetVersionAsync`, `PromptCreateAssetAsync`,
/// `CreatePlaceAsync`, `SavePlaceAsync` and the like) isn't here.
const ASSET_CALLS: [&str; 7] = [
    "CreateDataModelContentAsync",
    "CreateEditableImage",
    "CreateEditableImageAsync",
    "CreateEditableMesh",
    "CreateEditableMeshAsync",
    "CreateMeshPartAsync",
    "CreateSurfaceAppearanceAsync",
];

/// What the templates may call on `HttpService`: nothing that goes to the web.
const HTTP_CALLS: [&str; 2] = ["JSONDecode", "JSONEncode"];

/// What no template may hold outside its comments, in lower case. `loadstring` and `require` would run
/// code that this test doesn't see. `run_tests.luau` alone requires something: the fixture place's own
/// tests, which are what it is for.
const NEVER: [&str; 20] = [
    "plugin",
    "saveselected",
    "toroblox",
    "upload",
    "publish",
    "createassetasync",
    "createassetversion",
    "promptcreateasset",
    "saveplace",
    "insertservice",
    "importer",
    "importservice",
    "opencloud",
    "requestasync",
    "getasync",
    "postasync",
    "http://",
    "https://",
    "loadstring",
    "require(",
];

/// Luau that a Rust file must not hold outside its comments: it would be Luau that isn't a template,
/// so [`no_template_can_upload_or_reach_the_web`] wouldn't see it.
const NOT_IN_RUST: [&str; 12] = [
    "GetService",
    "AssetService",
    "InsertService",
    "CreateAsset",
    "SaveSelected",
    "ToRoblox",
    "SavePlace",
    "plugin:",
    "game:",
    "loadstring",
    "RequestAsync",
    "PostAsync",
];

/// Where the workspace's code starts a program, at how many places, and what for: a program could
/// upload too.
const STARTS_PROGRAMS: [(&str, usize, &str); 17] = [
    ("adapters/filesystem/src/git.rs", 1, "Git"),
    (
        "adapters/studio/src/connection/mod.rs",
        1,
        "Studio's own MCP server",
    ),
    (
        "benchmarks/roblox-answers/src/model.rs",
        2,
        "Claude Code, which answers the benchmark's questions: BetterStudio isn't built from this",
    ),
    ("core/src/paths.rs", 1, "a test's Windows command"),
    (
        "core/src/tools/reader.rs",
        1,
        "BetterStudio itself, to read a `.blend` file",
    ),
    ("core/src/tools/test_tool.rs", 1, "a tool only tests have"),
    (
        "knowledge/src/check/apart.rs",
        1,
        "BetterStudio itself, to check a script",
    ),
    ("knowledge/src/download.rs", 1, DOWNLOADS),
    ("sdk/cli/src/daemon.rs", 1, "BetterStudio's own daemon"),
    (
        "sdk/cli/src/knowledge.rs",
        1,
        "Git, to read this repository",
    ),
    (
        "toolkit/skill-package/src/folder.rs",
        1,
        "a test's `mkfifo`",
    ),
    (
        "toolkit/src/blender/folder.rs",
        2,
        "a test's `mkfifo`, and its Windows command",
    ),
    (
        "toolkit/src/blender/mod.rs",
        2,
        "the person's Blender: for its version, and with SCRIPTS",
    ),
    (
        "toolkit/src/blender/sandbox/macos.rs",
        1,
        "macOS's own `sandbox-exec`, which becomes the person's Blender: see [`IN_THE_SANDBOX`]",
    ),
    (
        "toolkit/src/blender/sandbox/windows.rs",
        1,
        "BetterStudio itself, to start that Blender in its sandbox",
    ),
    (
        "toolkit/src/process/unix.rs",
        6,
        "a shell that ends a tool's program in time, and its tests' `sleep` and `perl`",
    ),
    (
        "verification/src/store.rs",
        2,
        "a test's own program and its Windows command",
    ),
];

/// Where Windows itself is asked to start a program, which Rust's `Command` can't do in a sandbox: the same
/// Blender, with the words that `toolkit/src/blender/mod.rs` gives. Named twice: its import and its one use.
const STARTS_BY_HAND: (&str, usize) = ("toolkit/src/blender/sandbox/windows_starter.rs", 2);

/// The one way to the web: `curl` gets the public documentation that `betterstudio knowledge fetch`
/// is asked for, and the public model that `fetch-model` is. It sends nothing: see
/// [`the_one_program_that_reaches_the_web_only_downloads`].
const DOWNLOADS: &str = "curl, which only downloads";

/// Everything the download may tell `curl`. None of them sends a file or any other data, as
/// `--upload-file`, `--data`, `--form`, `--json` or `--request` would.
/// `--location` and the two that limit it only follow where the site sends on to.
const CURL_OPTIONS: [&str; 15] = [
    "--connect-timeout",
    "--disable",
    "--fail",
    "--location",
    "--max-filesize",
    "--max-redirs",
    "--max-time",
    "--output",
    "--proto",
    "--proto-redir",
    "--retry",
    "--show-error",
    "--silent",
    "--url",
    "--write-out",
];

/// The modules a script may import, and all it may use of each.
type Uses = &'static [(&'static str, &'static [&'static str])];

/// The scripts the program runs in Blender, with what they may use. Blender doesn't keep a script from the
/// web, not even with `--offline-mode`, which is for Blender's own features. The second one looks from
/// inside whether the sandbox holds, so it does try to connect: only to this computer.
const SCRIPTS: [(&str, Uses); 2] = [
    ("toolkit/src/blender/mesh_inspect.py", SCRIPT_USES),
    (CHECK_SCRIPT, CHECK_USES),
];

const CHECK_SCRIPT: &str = "toolkit/src/blender/sandbox/check.py";

const CHECK_USES: Uses = &[
    (
        "ctypes",
        &["CDLL", "byref", "c_int", "c_size_t", "create_string_buffer"],
    ),
    ("json", &["load"]),
    ("os", &["path.abspath", "path.dirname", "path.join"]),
    ("socket", &["create_connection"]),
];

const SCRIPT_USES: Uses = &[
    ("json", &["JSONEncoder", "load"]),
    ("math", &["degrees", "floor", "isfinite"]),
    (
        "os",
        &[
            "path.abspath",
            "path.basename",
            "path.dirname",
            "path.join",
            "path.splitext",
        ],
    ),
    (
        "bpy",
        &[
            "context.window.scene",
            "data.objects",
            "data.scenes",
            "ops.wm.open_mainfile",
            "types.Modifier",
            "types.Object",
        ],
    ),
    (
        "numpy",
        &[
            "abs",
            "add.reduceat",
            "arange",
            "array",
            "bincount",
            "cross",
            "empty",
            "flatnonzero",
            "float32",
            "float64",
            "int32",
            "isfinite",
            "linalg.det",
            "linalg.norm",
            "maximum.reduceat",
            "repeat",
            "round",
            "searchsorted",
            "spacing",
            "stack",
            "unique",
            "where",
        ],
    ),
];

/// Python's own ways to a module or to code that [`SCRIPT_USES`] wouldn't show.
const NOT_IN_SCRIPT: [&str; 8] = [
    "__import__",
    "__builtins__",
    "compile",
    "eval",
    "exec",
    "getattr",
    "globals",
    "vars",
];

/// Everything Blender may be told. `--python-expr` and `--addons` would run other code.
const BLENDER_OPTIONS: [&str; 7] = [
    "--background",
    "--disable-autoexec",
    "--factory-startup",
    "--offline-mode",
    "--python",
    "--python-exit-code",
    "--version",
];

/// The whole of macOS's sandbox, rule by rule: a rule that is gone or reaches further can let as much out as a
/// new one. Nothing here reaches the web or a service of macOS, or starts a second program: no `network`,
/// `mach-lookup` or `process-fork`. The one thing that isn't Blender's own is the graphics driver.
const IN_THE_SANDBOX: [&str; 16] = [
    r#"(version 1)"#,
    r#"(deny default)"#,
    r#"(allow process-exec (literal (param "PROGRAM")))"#,
    r#"(deny process-info*)"#,
    r#"(allow process-info* (target self))"#,
    r#"(deny nvram* file-map-executable)"#,
    r#"(deny iokit-get-properties (iokit-property "IOPlatformSerialNumber") (iokit-property "serial-number") (iokit-property "IOPlatformUUID"))"#,
    r#"(deny syscall-unix (syscall-number SYS_gethostuuid))"#,
    r#"(allow file-read* file-map-executable (subpath (param "APP")) (subpath "/System/Library") (subpath "/usr/lib"))"#,
    r#"(allow file-read* file-write-create file-write-data file-write-unlink (subpath (param "RUN")))"#,
    r#"(allow file-read* (literal "/"))"#,
    r#"(allow file-read-metadata (path-ancestors (param "APP")))"#,
    r#"(allow file-read* (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))"#,
    r#"(allow file-write-data (literal "/dev/null"))"#,
    r#"(allow sysctl-read (sysctl-name-prefix "hw.") (sysctl-name-prefix "kern.os") (sysctl-name "kern.hostname") (sysctl-name "kern.version"))"#,
    r#"(allow iokit-open-user-client (iokit-user-client-class "AppleParavirtDeviceUserClient") (iokit-user-client-class "AGXDeviceUserClient"))"#,
];

/// Every library the workspace is built from, its tests included. One that isn't on the list has to
/// be looked at first: can it reach the web, and does anything here then use it for that?
const LIBRARIES: &str = include_str!("libraries.txt");

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn files(dir: &Path, ending: &str, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !["target", "tests", "node_modules"].contains(&name.as_str())
                && !name.starts_with('.')
            {
                files(&path, ending, found);
            }
        } else if name.ends_with(ending) {
            found.push(path);
        }
    }
}

/// Every template, without its comments.
fn templates() -> Vec<(String, String)> {
    let mut found = Vec::new();
    files(&crate_dir().join("luau"), ".luau", &mut found);
    assert!(found.len() >= 7, "{found:?}");
    found.sort();
    let read = |path: &PathBuf| {
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            !text.contains("--[["),
            "{path:?}: only line comments, so that this can cut them"
        );
        let code: Vec<&str> = text
            .lines()
            .map(|line| line.split_once("--").map_or(line, |(code, _)| code))
            .collect();
        (path.display().to_string(), code.join("\n"))
    };
    found.iter().map(read).collect()
}

/// Every text in quotes in `code`, if none holds a quote itself.
fn names_in_quotes(code: &str) -> Vec<&str> {
    code.split('"').skip(1).step_by(2).collect()
}

/// What follows each `before` in `code`, up to the first character that isn't in a name.
fn names_after<'a>(code: &'a str, before: &str) -> Vec<&'a str> {
    code.match_indices(before)
        .map(|(at, _)| {
            let rest = &code[at + before.len()..];
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
            &rest[..end.unwrap_or(rest.len())]
        })
        .collect()
}

#[test]
fn no_template_can_upload_or_reach_the_web() {
    for (path, code) in templates() {
        let small = code.to_lowercase();
        let runs_the_tests = path.ends_with("run_tests.luau");
        for word in NEVER {
            if word == "require(" && runs_the_tests {
                continue;
            }
            assert!(!small.contains(word), "{path} holds {word}");
        }
        // Every service is named in plain text, and only the listed ones are.
        let services = names_after(&code, "GetService(\"");
        assert_eq!(services.len(), code.matches("GetService").count(), "{path}");
        let captures = Path::new(&path) == crate_dir().join("luau/capture.luau");
        for service in &services {
            let reads = CAPTURE_READS.iter().any(|(read, _)| read == service);
            let its_own = captures && (*service == "CoreGui" || reads);
            assert!(
                SERVICES.contains(service) || its_own,
                "{path} uses {service}"
            );
        }
        if captures {
            for (service, line) in CAPTURE_READS {
                assert_eq!(code.matches(line).count(), 1, "{path}: {service}");
                let named = services.iter().filter(|name| **name == service);
                assert_eq!(named.count(), 1, "{path}: {service}");
            }
            // It draws its mark there: it looks for it by name and puts it in, and nothing else.
            let line = "local CoreGui = game:GetService(\"CoreGui\")";
            let found = code.matches("CoreGui:FindFirstChild(MARK)").count();
            let put = code.matches("mark.Parent = CoreGui\n").count();
            assert_eq!(
                code.matches("CoreGui").count(),
                found + put + 2 * code.matches(line).count(),
                "{path}: CoreGui"
            );
        }
        assert_eq!(code.matches("FindService").count(), 0, "{path}");
        assert_eq!(code.matches("ServiceProvider").count(), 0, "{path}");
        for (service, calls) in [
            ("AssetService", &ASSET_CALLS[..]),
            ("HttpService", &HTTP_CALLS),
        ] {
            let called = names_after(&code, &format!("{service}:"));
            for call in &called {
                assert!(calls.contains(call), "{path} calls {service}:{call}");
            }
            // The rest of its mentions are `local X = game:GetService("X")`, so nothing hides a
            // call behind another name.
            let line = format!("local {service} = game:GetService(\"{service}\")");
            let mentions = code.matches(service).count();
            assert_eq!(
                mentions,
                called.len() + 2 * code.matches(&line).count(),
                "{path}: {service}"
            );
        }
    }
}

/// The folder of every package in the workspace, as `Cargo.toml` has them, so that a new one is looked
/// at too. The program is built from most of them.
fn parts() -> Vec<PathBuf> {
    let root = crate_dir().join("../..");
    let text = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let (_, rest) = text.split_once("members = [").expect("a list of members");
    let (members, _) = rest.split_once(']').unwrap();
    let members: Vec<&str> = members.split('"').skip(1).step_by(2).collect();
    assert!(
        members.iter().all(|member| !member.contains('*')),
        "{members:?}"
    );
    for known in ["core", "knowledge", "verification", "adapters/studio"] {
        assert!(members.contains(&known), "{members:?}");
    }
    // One inside another, such as sdk/cli, is seen with that one.
    let inside = |member: &str| {
        (members.iter()).any(|other| {
            member
                .strip_prefix(other)
                .is_some_and(|m| m.starts_with('/'))
        })
    };
    // Cargo also builds a folder in that another package names and the list doesn't. The lock file
    // has them all: a package from here has no source.
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let name = |text: &str| {
        Some(
            text.split("\nname = \"")
                .nth(1)?
                .split('"')
                .next()?
                .to_string(),
        )
    };
    let built: BTreeSet<String> = lock
        .split("[[package]]")
        .filter(|package| !package.contains("\nsource = "))
        .filter_map(name)
        .collect();
    let listed: BTreeSet<String> = (members.iter())
        .map(|member| std::fs::read_to_string(root.join(member).join("Cargo.toml")).unwrap())
        .map(|text| name(&text).expect("a package's name"))
        .collect();
    assert_eq!(
        built, listed,
        "a package that isn't in the root Cargo.toml's `members`: nothing here looks at it"
    );
    let own = members.iter().filter(|member| !inside(member));
    own.map(|member| root.join(member)).collect()
}

/// A file's path from the repository's root, with `/`.
fn from_root(path: &Path) -> String {
    let root = crate_dir().join("../..");
    let path = path.strip_prefix(&root).unwrap();
    path.to_string_lossy().replace('\\', "/")
}

/// Every Rust file of the program, without the lines that are comments.
fn rust_files() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for part in parts() {
        files(&part, ".rs", &mut found);
    }
    assert!(found.len() > 50, "{}", found.len());
    found.sort();
    let read = |path: &PathBuf| {
        let text = std::fs::read_to_string(path).unwrap();
        let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
        (from_root(path), code.collect::<Vec<_>>().join("\n"))
    };
    found.iter().map(read).collect()
}

/// The bits of Roblox that `capture`'s unit tests run its template in. Never sent: only the module of
/// those tests reads it, and the program is built without that one.
const STANDIN: &str = "adapters/studio/src/capture/standin.luau";

/// Luau reaches Studio only as one of the templates.
#[test]
fn only_the_templates_are_sent_as_luau() {
    let mut luau = Vec::new();
    for part in parts() {
        files(&part, ".luau", &mut luau);
        files(&part, ".lua", &mut luau);
    }
    for path in luau.iter().map(|path| from_root(path)) {
        let template = path.starts_with("adapters/studio/luau/");
        assert!(
            template || path == STANDIN,
            "{path} isn't where the templates are"
        );
    }
    for (path, code) in rust_files() {
        for word in NOT_IN_RUST {
            assert!(!code.contains(word), "{path} holds {word}");
        }
        let reads = code.contains("\"standin.luau") || code.contains("/standin.luau");
        let its_tests = path == "adapters/studio/src/capture/template_tests.rs";
        assert!(!reads || its_tests, "{path} reads {STANDIN}");
    }
    let capture = crate_dir().join("src/capture.rs");
    let capture = std::fs::read_to_string(capture).unwrap();
    assert!(capture.contains("#[cfg(test)]\nmod template_tests;"));
    let mut sources = Vec::new();
    files(&crate_dir().join("src"), ".rs", &mut sources);
    let senders: BTreeSet<String> = sources
        .iter()
        .filter(|path| std::fs::read_to_string(path).unwrap().contains("\"code\""))
        .map(|path| {
            let path = path.strip_prefix(crate_dir()).unwrap();
            path.to_string_lossy().replace('\\', "/")
        })
        .collect();
    let known = [
        "src/capture.rs",
        "src/import/script.rs",
        "src/playtest.rs",
        "src/probe.rs",
        "src/rig.rs",
        "src/write.rs",
    ];
    assert_eq!(
        senders,
        known.map(String::from).into(),
        "each fills a template of luau/"
    );
}

#[test]
fn no_studio_tool_it_can_call_uploads() {
    for tool in StudioTool::ALL {
        let name = tool.name();
        for word in [
            "upload", "publish", "save", "insert", "import", "cloud", "generate", "asset",
        ] {
            assert!(!name.contains(word), "{name}");
        }
    }
    for tool in [
        "upload_image",
        "insert_asset",
        "open_cloud_invoke",
        "save_place",
    ] {
        assert!(EXCLUDED.contains(&tool));
        assert_eq!(StudioTool::from_name(tool), None);
    }
}

/// A program such as `curl` could upload, so whoever starts another one has to come by here.
#[test]
fn it_starts_only_the_programs_that_were_looked_at() {
    let starts: Vec<(String, usize)> = (rust_files().into_iter())
        .map(|(path, code)| (path, code.matches("Command::new(").count()))
        .filter(|(_, count)| *count > 0)
        .collect();
    let known = STARTS_PROGRAMS.map(|(path, count, _)| (path.to_string(), count));
    assert_eq!(
        starts, known,
        "look at what it starts, then change the list"
    );
    let by_hand: Vec<(String, usize)> = (rust_files().into_iter())
        .map(|(path, code)| {
            let ways = ["CreateProcess", "ShellExecute", "WinExec", "posix_spawn"];
            (path, ways.map(|way| code.matches(way).count()).iter().sum())
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    let (path, count) = STARTS_BY_HAND;
    assert_eq!(by_hand, [(path.to_string(), count)]);
    let downloads = STARTS_PROGRAMS.iter().find(|(.., what)| *what == DOWNLOADS);
    let (downloads, ..) = downloads.unwrap();
    for (path, code) in rust_files() {
        for word in [
            "curl.exe",
            "/curl",
            "\"curl\"",
            "\"wget",
            "Invoke-WebRequest",
            "Invoke-RestMethod",
        ] {
            assert!(
                path == *downloads || !code.contains(word),
                "{path} holds {word}"
            );
        }
    }
}

#[test]
fn the_one_program_that_reaches_the_web_only_downloads() {
    let files = rust_files();
    let read = |wanted: &str| &files.iter().find(|(path, _)| path == wanted).unwrap().1;
    let code = read("knowledge/src/download.rs");
    let mut told = names_in_quotes(code);
    told.retain(|text| text.starts_with('-'));
    told.sort_unstable();
    assert_eq!(told, CURL_OPTIONS, "look at what a new one does");
    // An option that isn't in plain text there would come from somewhere else.
    let given: Vec<&str> = names_after(code, ".arg(")
        .into_iter()
        .chain(names_after(code, ".args("))
        .collect();
    assert_eq!(
        given
            .iter()
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>(),
        [&"to", &"url"]
    );
}

/// Where a program is started without a turn in `process::one_at_a_time`, at how many places, and why
/// it can't keep another one's files: on macOS, one that another thread starts at the same moment
/// could.
const WITHOUT_A_TURN: [(&str, usize, &str); 8] = [
    ("adapters/studio/src/write.rs", 1, "not a program's status"),
    ("core/src/paths.rs", 1, "a test's, for Windows"),
    (
        "knowledge/src/download.rs",
        1,
        "`betterstudio knowledge` starts one program after the other, from one thread",
    ),
    ("sdk/cli/src/knowledge.rs", 2, "the same command"),
    (
        "toolkit/skill-package/src/folder.rs",
        1,
        "a test's `mkfifo`",
    ),
    (
        "toolkit/src/blender/folder.rs",
        2,
        "a test's `mkfifo`, and its Windows command",
    ),
    (
        "toolkit/src/process/windows.rs",
        1,
        "on Windows the standard library sees to it",
    ),
    (
        "verification/src/store.rs",
        2,
        "a test's own program and its Windows command",
    ),
];

#[test]
fn every_program_takes_its_turn_to_start() {
    let without = |code: &str| {
        let all = [".spawn()", ".output()", ".status()"].map(|start| code.matches(start).count());
        let turns = (code.split("one_at_a_time(|| ").skip(1))
            .filter(|rest| match rest.strip_prefix('{') {
                // More than one thing in the turn: the start is the last of them.
                Some(rest) => {
                    let block = rest.split("})").next().unwrap();
                    block.trim_end().ends_with(".spawn()")
                }
                None => rest.split(')').next().unwrap().ends_with(".spawn("),
            })
            .count();
        all.iter().sum::<usize>() - turns
    };
    let starts: Vec<(String, usize)> = (rust_files().into_iter())
        .map(|(path, code)| (path, without(&code)))
        .filter(|(_, count)| *count > 0)
        .collect();
    let known = WITHOUT_A_TURN.map(|(path, count, _)| (path.to_string(), count));
    assert_eq!(starts, known, "let it take a turn, or say why it needn't");
}

/// Whether `code` has `name` as a whole word.
fn has_word(code: &str, name: &str) -> bool {
    code.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| word == name)
}

/// Asserts that a script imports these modules and uses nothing else of them.
fn uses_only(code: &str, uses: Uses) {
    let imports: BTreeSet<&str> = code.lines().filter(|l| has_word(l, "import")).collect();
    let known: Vec<String> = (uses.iter())
        .map(|(module, _)| format!("import {module}"))
        .collect();
    assert_eq!(imports, known.iter().map(String::as_str).collect());
    for (module, uses) in uses {
        for (at, _) in code.match_indices(module) {
            let in_name = |c: char| c.is_alphanumeric() || c == '_';
            let (before, rest) = (&code[..at], &code[at + module.len()..]);
            // Part of another name, as in `request.json`, or its import.
            if before.ends_with(|c| in_name(c) || c == '.')
                || rest.starts_with(in_name)
                || before.ends_with("\nimport ")
            {
                continue;
            }
            let end = rest.find(|c| !in_name(c) && c != '.');
            let used = &rest[..end.unwrap_or(rest.len())];
            let known = used.strip_prefix('.').is_some_and(|u| uses.contains(&u));
            assert!(known, "it uses {module}{used}: look at what that does");
        }
    }
    for word in NOT_IN_SCRIPT {
        assert!(!has_word(code, word), "it uses {word}");
    }
}

#[test]
fn the_scripts_in_blender_only_measure() {
    let mut scripts = Vec::new();
    for part in parts() {
        files(&part, ".py", &mut scripts);
    }
    // A disk lists them in any order.
    scripts.sort();
    let paths: Vec<String> = scripts.iter().map(|path| from_root(path)).collect();
    let known = SCRIPTS.map(|(path, _)| path);
    assert_eq!(paths, known, "look at what a new one does");
    for (script, (path, uses)) in scripts.iter().zip(SCRIPTS) {
        let code = std::fs::read_to_string(script).unwrap();
        uses_only(&code, uses);
        if path == CHECK_SCRIPT {
            let connects =
                r#"socket.create_connection(("127.0.0.1", port), timeout=CONNECT_SECONDS).close()"#;
            assert_eq!(code.matches("socket.").count(), 1);
            assert!(code.contains(connects), "it connects elsewhere, or sends");
            // All of the system's own library that it calls: a question that changes nothing.
            assert_eq!(code.matches("CDLL").count(), 1);
            assert!(code.contains("system = ctypes.CDLL(None).sysctl\n"));
            assert!(code.contains("(ctypes.c_int * 3)(1, 49, number)\n"));
        }
    }

    let rust = rust_files();
    let given: Vec<&str> = (rust.iter())
        .flat_map(|(_, code)| names_after(code, "blender::script("))
        .collect();
    assert_eq!(given, ["MESH_INSPECT"], "look at what a new script does");
    let read = |wanted: &str| &rust.iter().find(|(path, _)| path == wanted).unwrap().1;
    let starts = read("toolkit/src/blender/mod.rs");
    assert!(starts.contains("const MESH_INSPECT: &str = include_str!(\"mesh_inspect.py\");"));
    // The check's text comes from its file, and nothing else is run in its place.
    let sandbox = read("toolkit/src/blender/sandbox/mod.rs");
    for once in [
        "const CHECK: &str = include_str!(\"check.py\");",
        "const CHECK_SCRIPT: &str = \"check.py\";",
        "fs::write(folder.join(CHECK_SCRIPT), CHECK)?;",
    ] {
        assert_eq!(sandbox.matches(once).count(), 1, "{once}");
    }
    let mentions = |code: &str, name| {
        let words = code.split(|c: char| !c.is_alphanumeric() && c != '_');
        words.filter(|word| *word == name).count()
    };
    // All that has to do with Blender, the systems' own sandboxes too. Whoever writes another text to a
    // script has to name it once more.
    let blender: Vec<&str> = (rust.iter())
        .filter(|(path, _)| path.starts_with("toolkit/src/blender/"))
        .map(|(_, code)| code.as_str())
        .collect();
    for (name, times) in [("CHECK", 2), ("CHECK_SCRIPT", 3), ("SCRIPT", 5)] {
        let found: usize = blender.iter().map(|code| mentions(code, name)).sum();
        assert_eq!(found, times, "{name}: look at what is written there");
    }
    let named: Vec<&str> = blender
        .iter()
        .flat_map(|code| names_in_quotes(code))
        .collect();
    let mut python = named.clone();
    python.retain(|text| text.contains(".py"));
    python.sort_unstable();
    let known = ["check.py", "check.py", "mesh_inspect.py", "script.py"];
    assert_eq!(python, known, "look at what a new one does");
    let told: BTreeSet<&str> = (named.into_iter())
        .filter(|text| text.starts_with("--"))
        .collect();
    assert_eq!(told, BLENDER_OPTIONS.into(), "look at what a new one does");
}

#[test]
fn macos_sandbox_lets_blender_do_only_what_was_looked_at() {
    let path = crate_dir().join("../../toolkit/src/blender/sandbox/macos.sb");
    let text = std::fs::read_to_string(path).unwrap();
    let code = text.lines().map(|line| line.split(';').next().unwrap());
    // Without the notes, and on one line, whatever the layout is.
    let code: Vec<&str> = code.flat_map(str::split_whitespace).collect();
    let looked_at = IN_THE_SANDBOX.join(" ");
    assert_eq!(code.join(" "), looked_at, "look at what a change lets out");
}

/// Outside Studio, uploading takes a web request. The program has no library for one, no address of
/// Roblox's that takes uploads and no key. Its one way to the web is the download in
/// [`the_one_program_that_reaches_the_web_only_downloads`].
#[test]
fn nothing_the_program_is_built_from_uploads() {
    let root = crate_dir().join("../..");
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap();
    // What comes from outside has a source; the workspace's own packages have none.
    let packages: BTreeSet<&str> = lock
        .split("[[package]]")
        .filter(|package| package.contains("\nsource = "))
        .filter_map(|package| package.split("name = \"").nth(1)?.split('"').next())
        .collect();
    let known: BTreeSet<&str> = LIBRARIES.lines().collect();
    let new: Vec<_> = packages.difference(&known).collect();
    let gone: Vec<_> = known.difference(&packages).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "new libraries: {new:?}; no longer there: {gone:?}. Look at what a new one can do, then \
         change adapters/studio/tests/adapter/libraries.txt"
    );
    for library in [
        "reqwest",
        "hyper",
        "ureq",
        "curl",
        "isahc",
        "surf",
        "attohttpc",
        "minreq",
        "h2",
        "quinn",
        "rustls",
        "native-tls",
        "openssl",
        "tungstenite",
        "rbxcloud",
        "roblox_install",
    ] {
        assert!(!known.contains(library), "{library} goes to the web");
    }
    let mut sources = Vec::new();
    for part in parts() {
        files(&part, ".rs", &mut sources);
        files(&part, ".luau", &mut sources);
        files(&part, ".py", &mut sources);
    }
    assert!(sources.len() > 50, "{}", sources.len());
    for path in sources {
        let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
        for word in [
            "apis.roblox",
            "data.roblox",
            "www.roblox",
            "x-api-key",
            "roblosecurity",
        ] {
            assert!(!text.contains(word), "{} holds {word}", path.display());
        }
    }
}
