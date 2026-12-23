//! Files made to be costly to read: nested so deep that a reader could run out of stack, which ends
//! the whole program. Each is read on a thread with 1 MB, the usual stack on Windows.

mod support;

use betterstudio_skill_package::{LockFile, MOST_FILE_BYTES, Reason, Refused};
use support::Copy;

fn on_a_small_stack<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(1024 * 1024);
        thread.spawn_scoped(scope, run).unwrap().join().unwrap()
    })
}

fn read(file: &str, text: &str) -> Refused {
    assert!(text.len() <= MOST_FILE_BYTES);
    let copy = Copy::new();
    copy.write(file, text);
    on_a_small_stack(|| copy.read().map(drop).unwrap_err())
}

/// Curly-brace tables inside each other, each under a name of `dots` parts.
fn nested(tables: usize, dots: usize) -> String {
    let name = vec!["a"; dots].join(".");
    format!(
        "{}1{}",
        format!("{{{name}=").repeat(tables),
        "}".repeat(tables)
    )
}

#[test]
fn the_deepest_skill_toml_is_refused_like_any_other() {
    // One more of either is over what the TOML reader allows.
    let deepest = nested(79, 80);
    for text in [
        format!("zqx = {deepest}"),
        // The reader throws the second away itself.
        format!("zqx = {deepest}\nzqx = {deepest}"),
        format!("zqx = 1\nzqx.zqx = {deepest}"),
        // And the whole when the end is wrong.
        format!("zqx = {deepest}\nzqx"),
        format!("zqx = {}", nested(80, 80)),
        format!("zqx = {}", nested(79, 81)),
        format!("zqx = {}", nested(79, 400)),
        format!("zqx = {}", nested(1000, 20)),
    ] {
        let refused = read("skill.toml", &text);
        assert_eq!(refused.reason, Reason::Broken, "{refused}");
        // `format_version` counts wherever it is in the top table.
        if !refused.to_string().contains("isn't valid TOML") {
            for newer in [
                format!("format_version = 2\n{text}"),
                format!("{text}\nformat_version = 2"),
            ] {
                let refused = read("skill.toml", &newer);
                assert_eq!(refused.reason, Reason::NewerFormat, "{refused}");
            }
        }
    }
    let refused = read("skill.toml", &format!("zqx = {deepest}")).to_string();
    assert!(
        refused.contains("a field the format doesn't know"),
        "{refused}"
    );
}

#[test]
fn deep_json_is_refused_like_any_other() {
    for (start, end) in [("[", "]"), ("{\"zqx\":", "}")] {
        for deep in [120, 5000] {
            let text = format!("{}1{}", start.repeat(deep), end.repeat(deep));
            let refused = read("licenses.json", &text);
            assert_eq!(refused.reason, Reason::Broken, "{refused}");
            let refused = on_a_small_stack(|| LockFile::parse(text.as_bytes()).unwrap_err());
            assert_eq!(refused.reason, Reason::Broken, "{refused}");
        }
    }
}

#[test]
fn a_page_made_to_be_costly_is_read_like_any_other() {
    for again in [
        "> ",
        "- ",
        "1. ",
        "[",
        "![",
        "*a_",
        "`",
        "``` ",
        "<!--",
        "<a ",
        "[a](",
        "[a]: b\n",
        "\\",
        "&",
        "- a\n",
        "> a\n\n",
        "a\n",
        "*",
        "_a ",
        "](",
        "<",
        "# ",
        "# \n",
        "[^a]: ",
        "|a",
        "\t",
        "<!",
        "a**b",
        "$",
        "~~",
        "[a][",
        "- - a\n  ",
    ] {
        let page = again.repeat(MOST_FILE_BYTES / again.len());
        let copy = Copy::new();
        copy.write("SKILL.md", page);
        let refused = on_a_small_stack(|| copy.check().map(drop).unwrap_err());
        assert_eq!(refused.reason, Reason::Broken);
    }
}

/// Looking for headings in such a page took 4 s in a release build and 30 in a debug one.
#[test]
fn a_page_far_over_its_limit_is_refused_at_once() {
    let copy = Copy::new();
    let mut page = "- ".repeat(16_000) + "```\n";
    page.push_str(&"\n".repeat(MOST_FILE_BYTES - page.len()));
    copy.write("SKILL.md", page);
    let started = std::time::Instant::now();
    let refused = copy.check().unwrap_err();
    let took = started.elapsed();
    assert!(refused.to_string().contains("may have at most 1700"));
    assert!(took < std::time::Duration::from_secs(3), "{took:?}");
}
