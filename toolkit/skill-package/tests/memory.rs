//! How much memory reading takes. Alone in its file, because it counts what the whole program holds.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use betterstudio_skill_package::{LockFile, MOST_FILE_BYTES, MOST_LOCK_BYTES};
use support::Copy;

/// The system's memory, with a count of what is held and the most there was.
struct Counted;

static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(
            HELD.fetch_add(layout.size(), Relaxed) + layout.size(),
            Relaxed,
        );
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Counted = Counted;

/// The most bytes held at once while `run` ran, on top of what was held before.
fn most_held(run: impl FnOnce()) -> usize {
    let before = HELD.load(Relaxed);
    MOST.store(before, Relaxed);
    run();
    MOST.load(Relaxed) - before
}

/// `start`, then `again` as often as it fits, then `end`.
fn fill(start: &str, again: &str, end: &str, most: usize) -> String {
    let times = (most - start.len() - end.len()) / again.len();
    format!("{start}{}{end}", again.repeat(times))
}

/// As many lines as fit, each made from its number.
fn numbered(line: impl Fn(usize) -> String) -> String {
    let mut text = String::new();
    for line in (0..).map(line) {
        if text.len() + line.len() > MOST_FILE_BYTES {
            break;
        }
        text += &line;
    }
    text
}

#[test]
fn a_file_takes_no_more_memory_than_a_small_multiple_of_its_size() {
    let size = MOST_FILE_BYTES;
    let long = "k".repeat(32_000);
    let deep = "a.".repeat(70);
    let nested = format!("{}1{},", "{a=".repeat(70), "}".repeat(70));
    let toml = [
        fill(&format!("{long} = ["), "1,", "]", size),
        fill("a = [", "[],", "]", size),
        fill("a = [", "{a=1},", "]", size),
        fill("", "[[a]]\n", "", size),
        numbered(|n| format!("k{n}=1\n")),
        numbered(|n| format!("k{n}.a.b=1\n")),
        numbered(|n| format!("[k{n}.a.b]\n")),
        numbered(|n| format!("k{n}.{deep}b=1\n")),
        numbered(|n| format!("[k{n}.{deep}b]\n")),
        fill("a = [", &nested, "]", size),
        fill("a = [", &format!("{{{deep}b=1}},"), "]", size),
        fill("a = ", "[", "", size),
        fill("", "=\n", "", size),
    ];
    let json = |size| {
        [
            fill(&format!("{{\"{long}\":["), "1,", "1]}", size),
            fill("[", "[],", "1]", size),
            fill("[", "{\"\":1},", "1]", size),
            fill("[", "{\"\":{\"\":[1]}},", "1]", size),
        ]
    };
    let check = |name: &str, text: &str, times: usize, run: &dyn Fn()| {
        let start = text.get(..40).unwrap_or(text);
        let held = most_held(run) / text.len();
        println!("{held} times the size: {name}, {start:?}");
        assert!(held <= times, "{held} times the size: {name}, {start:?}");
    };
    // The TOML reader itself holds about 1,300 bytes for a table with one field, which can be
    // written in two letters. So a file of nothing but those takes about 42 MB, and none more.
    let files = [
        ("skill.toml", &toml[..], 800),
        ("licenses.json", &json(size)[..], 100),
    ];
    for (name, texts, times) in files {
        for text in texts {
            assert!(text.len() <= size && text.len() > size - 200);
            let copy = Copy::new();
            copy.write(name, text);
            check(name, text, times, &|| drop(copy.read()));
        }
    }
    for text in json(MOST_LOCK_BYTES) {
        check("the lock file", &text, 100, &|| {
            drop(LockFile::parse(text.as_bytes()))
        });
    }
}
