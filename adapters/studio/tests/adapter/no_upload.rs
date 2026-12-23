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

/// The only lines that may hold a word of [`NOT_IN_RUST`], each once and exactly like this. They are
/// no Luau: `knowledge.lookup` looks for a method with this name in Roblox's reference, and a made-up
/// reference in its tests has one. That package can't send anything to Studio.
const NAMES_LOOKED_UP: [(&str, &str); 2] = [
    (
        "knowledge/src/lookup/names.rs",
        "const GIVES_SERVICES: &str = \"GetService\";",
    ),
    ("knowledge/tests/lookup.rs", "  - name: Foreman:GetService"),
];

/// Where the workspace's code starts a program, at how many places, and what for: a program could
/// upload too.
const STARTS_PROGRAMS: [(&str, usize, &str); 11] = [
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
    ("core/src/tools/test_tool.rs", 1, "a tool only tests have"),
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
        "toolkit/src/process/unix.rs",
        5,
        "a shell that ends a tool's program in time, and its tests' `sleep`",
    ),
    (
        "verification/src/store.rs",
        2,
        "a test's own program and its Windows command",
    ),
];

/// The one way to the web: `curl` gets the public documentation that `betterstudio knowledge fetch`
/// is asked for. It sends nothing: see [`the_one_program_that_reaches_the_web_only_downloads`].
const DOWNLOADS: &str = "curl, which only downloads";

/// Everything the download may tell `curl`. None of them sends a file or any other data, as
/// `--upload-file`, `--data`, `--form`, `--json` or `--request` would.
const CURL_OPTIONS: [&str; 12] = [
    "--connect-timeout",
    "--disable",
    "--fail",
    "--max-filesize",
    "--max-time",
    "--output",
    "--proto",
    "--retry",
    "--show-error",
    "--silent",
    "--url",
    "--write-out",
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
        for service in &services {
            assert!(SERVICES.contains(service), "{path} uses {service}");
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
    let knowledge = crate_dir().join("../../knowledge/Cargo.toml");
    let knowledge = std::fs::read_to_string(knowledge).unwrap();
    assert!(!knowledge.contains("adapter"), "it could reach Studio");
    for (path, code) in rust_files() {
        let mut lines: Vec<&str> = code.lines().collect();
        for (_, known) in NAMES_LOOKED_UP.iter().filter(|(file, _)| *file == path) {
            let at = lines.iter().position(|line| line == known);
            lines.remove(at.unwrap_or_else(|| panic!("{path} no longer holds {known}")));
        }
        let code = lines.join("\n");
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
