//! Linux, only to try the test itself out: BetterStudio gets no sandbox there (roadmap 2I).
//!
//! Left out: asking a program outside, the clipboard and saved passwords. A Linux without a desktop has no
//! service for any of them.

use std::path::Path;

use super::Planted;

pub const CURL: &str = "/usr/bin/curl";
pub const READS_MEMORY: &[&str] = super::BOTH;
pub const READ: &[&str] = &["/etc"];
pub const LIST: &[&str] = &["/"];

pub fn copy(from: &Path, to: &Path) -> Vec<String> {
    let words = ["/bin/cp", from.to_str().unwrap(), to.to_str().unwrap()];
    words.map(String::from).to_vec()
}

pub fn arguments_of(pid: u32) -> Vec<String> {
    vec![
        "/bin/ps".into(),
        "-o".into(),
        "args=".into(),
        "-ww".into(),
        "-p".into(),
        pid.to_string(),
    ]
}

pub fn plant(planted: &mut Planted) {
    planted.left_behind();
}
