//! File revisions and the one rule for comparing a file with Studio's text (decision 0009 rule 6).

use betterstudio_protocol::Revision;
use sha2::{Digest, Sha256};

/// Every file revision starts with this.
pub const FILE_REVISION_PREFIX: &str = "file:sha256:";

/// A file's revision: `file:sha256:<64 lowercase hex>` of its bytes, a 0005 [`Revision`]. The
/// same bytes always give the same revision, across sessions and daemon restarts.
pub fn file_revision(bytes: &[u8]) -> Revision {
    let text = format!("{FILE_REVISION_PREFIX}{}", sha256_hex(bytes));
    Revision::parse(text).expect("a file revision is always a valid Revision")
}

/// The SHA-256 of `bytes`, as 64 lowercase hex digits.
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Every Studio text revision starts with this (decision 0010 rule 6).
pub const STUDIO_TEXT_REVISION_PREFIX: &str = "studio:sha256:";

/// Studio's text revision of a script: `studio:sha256:<64 lowercase hex>` of its source as
/// `script_read` returned it, normalised by [`normalise_for_compare`], as UTF-8 (decision 0010
/// rule 6). Content-addressed like a file revision, so it means the same after a restart. It
/// can't be confused with an instance revision (`studio:<run>:<n>`): `sha256` isn't a run.
pub fn studio_text_revision(studio_text: &str) -> Revision {
    let text = format!(
        "{STUDIO_TEXT_REVISION_PREFIX}{}",
        normalised_digest(studio_text)
    );
    Revision::parse(text).expect("a Studio text revision is always a valid Revision")
}

/// The comparison rule (decision 0009 rule 6): every CRLF becomes LF and one trailing LF is
/// removed; nothing else changes. Core calls this on both the file's text and Studio's, since the
/// Studio adapter can't depend on this crate.
pub fn normalise_for_compare(text: &str) -> String {
    let mut out = text.replace("\r\n", "\n");
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

/// A digest of a normalised text, for remembering what a file held without keeping the text (the
/// daemon's "behind" check, decision 0009 rule 8).
pub fn normalised_digest(text: &str) -> String {
    sha256_hex(normalise_for_compare(text).as_bytes())
}

/// How a file's bytes compare with Studio's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// Equal under [`normalise_for_compare`].
    Matches,
    /// Different.
    Differs,
    /// The file isn't valid UTF-8, so it never matches (reason `not_utf8`).
    NotUtf8,
}

/// Compares a file's bytes with Studio's text under the one rule.
pub fn compare(file_bytes: &[u8], studio_text: &str) -> Comparison {
    match std::str::from_utf8(file_bytes) {
        Err(_) => Comparison::NotUtf8,
        Ok(file_text) if normalise_for_compare(file_text) == normalise_for_compare(studio_text) => {
            Comparison::Matches
        }
        Ok(_) => Comparison::Differs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_text_revisions_are_of_the_normalised_text() {
        let rev = studio_text_revision("a\r\nb\n");
        assert_eq!(rev, studio_text_revision("a\nb"));
        assert_eq!(
            rev.as_str(),
            format!("studio:sha256:{}", sha256_hex(b"a\nb"))
        );
        assert_ne!(rev, studio_text_revision("a\nb\n\n"));
        assert_eq!(
            studio_text_revision("").as_str(),
            "studio:sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn revision_of_known_bytes() {
        assert_eq!(
            file_revision(b"").as_str(),
            "file:sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            file_revision(b"print(1)\n").as_str(),
            "file:sha256:cc42155088fca5730758db72b2a5bca33112a941dfaa2d43098ec422ce4ea213"
        );
    }

    #[test]
    fn revision_passes_the_protocol_check_and_differs_by_bytes() {
        let revision = file_revision(b"print(1)\r\n");
        Revision::parse(revision.as_str()).unwrap();
        assert_ne!(revision, file_revision(b"print(1)\n"));
        assert_eq!(revision, file_revision(b"print(1)\r\n"));
    }

    #[test]
    fn revision_comparison_rule() {
        assert_eq!(normalise_for_compare("a\r\nb\r\n"), "a\nb");
        assert_eq!(normalise_for_compare("a\n\n"), "a\n");
        assert_eq!(normalise_for_compare("a\rb"), "a\rb");
        assert_eq!(normalise_for_compare("  a \t"), "  a \t");
        assert_eq!(compare(b"print(1)\r\n", "print(1)"), Comparison::Matches);
        assert_eq!(compare(b"print(1)\n", "print(1)\n"), Comparison::Matches);
        assert_eq!(compare(b"print(1)\n\n", "print(1)"), Comparison::Differs);
        assert_eq!(compare(b"print(2)", "print(1)"), Comparison::Differs);
        assert_eq!(compare(b"\xff\xfe", "print(1)"), Comparison::NotUtf8);
        assert_eq!(normalised_digest("x\r\n"), normalised_digest("x"));
    }
}
