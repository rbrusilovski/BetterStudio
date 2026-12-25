//! Downloads with the `curl` that macOS and Windows come with, so BetterStudio itself holds no
//! network code. Only `fetch` and `fetch-model` use it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::{Error, ErrorKind, Result};

/// The most one download may be. The creator docs, the largest, are about 6 MB.
const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;

/// Gets one address into a file. Tests use a made-up one.
pub trait Download {
    /// Writes what `url` answers to `to`. [`ErrorKind::Missing`] when it answers that there is
    /// nothing there, [`ErrorKind::Download`] when it can't be reached or fails otherwise.
    fn get(&self, url: &str, to: &Path) -> Result<()>;
}

/// The computer's own curl.
#[derive(Debug, Clone, Copy, Default)]
pub struct Curl;

impl Curl {
    /// The one that ships with the system, not another that happens to come first in `PATH`.
    fn program() -> PathBuf {
        let system = if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            Path::new(&root).join("System32").join("curl.exe")
        } else {
            PathBuf::from("/usr/bin/curl")
        };
        if system.is_file() {
            system
        } else {
            PathBuf::from("curl")
        }
    }
}

impl Download for Curl {
    fn get(&self, url: &str, to: &Path) -> Result<()> {
        Self::run(url, to, false)
    }
}

/// The same, for an address that sends on to another site, as Hugging Face's do. Only for a file
/// whose SHA-256 is known: nothing else says who sent it in the end.
#[derive(Debug, Clone, Copy, Default)]
pub struct CurlAcrossSites;

impl Download for CurlAcrossSites {
    fn get(&self, url: &str, to: &Path) -> Result<()> {
        Curl::run(url, to, true)
    }
}

impl Curl {
    fn run(url: &str, to: &Path, across_sites: bool) -> Result<()> {
        let failed = |why: &str| {
            Error::new(
                ErrorKind::Download,
                format!(
                    "couldn't download {url}: {why}. Check the internet connection and try again"
                ),
            )
        };
        let mut command = Command::new(Self::program());
        command
            // First, so a person's own .curlrc can't change what follows.
            .arg("--disable")
            .args(["--silent", "--show-error", "--fail"])
            .args(["--proto", "=https", "--retry", "2"])
            .args(["--connect-timeout", "30", "--max-time", "600"])
            .args(["--max-filesize", &MAX_DOWNLOAD.to_string()])
            .args(["--write-out", "%{http_code}"])
            .arg("--output")
            .arg(to)
            .arg("--url")
            .arg(url)
            .stdin(Stdio::null());
        if across_sites {
            command.args(["--location", "--max-redirs", "5", "--proto-redir", "=https"]);
        }
        let output = command
            .output()
            .map_err(|err| failed(&format!("curl didn't start ({err})")))?;
        if !output.status.success() {
            // Not found, gone, or taken down for legal reasons.
            if [&b"404"[..], b"410", b"451"].contains(&output.stdout.trim_ascii()) {
                return Err(Error::new(
                    ErrorKind::Missing,
                    format!("there is nothing at {url} any more"),
                ));
            }
            // curl's own number for a file it couldn't write.
            if output.status.code() == Some(23) {
                return Err(Error::new(
                    ErrorKind::Io,
                    "couldn't save a download. Is the disk full?",
                ));
            }
            let said = String::from_utf8_lossy(&output.stderr);
            let last = said.trim().lines().last().unwrap_or("curl gave no reason");
            return Err(failed(last));
        }
        // Older versions of curl only apply the limit when the server says the size first.
        let size = fs::metadata(to)
            .map_err(|err| Error::io("read the download", &err))?
            .len();
        if size > MAX_DOWNLOAD {
            return Err(failed("it is far larger than it should be"));
        }
        Ok(())
    }
}
