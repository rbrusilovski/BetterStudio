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
const NEVER: [&str; 17] = [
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

/// Luau reaches Studio only as one of the templates.
#[test]
fn only_the_templates_are_sent_as_luau() {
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
        "src/import/script.rs",
        "src/playtest.rs",
        "src/probe.rs",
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

/// Outside Studio, uploading takes a web request. Nothing in the program makes any: it has no
/// library for them, no address of Roblox's and no key.
#[test]
fn the_program_has_no_way_to_the_web() {
    let root = crate_dir().join("../..");
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let packages: BTreeSet<&str> = lock
        .lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .collect();
    assert!(
        packages.contains("betterstudio-adapter-studio\""),
        "it read the list"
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
        assert!(
            !packages.contains(format!("{library}\"").as_str()),
            "{library}"
        );
    }
    let mut sources = Vec::new();
    for part in ["adapters", "core", "sdk", "toolkit"] {
        files(&root.join(part), ".rs", &mut sources);
        files(&root.join(part), ".luau", &mut sources);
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
