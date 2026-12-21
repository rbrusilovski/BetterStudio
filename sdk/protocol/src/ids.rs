//! Typed identifiers the envelope carries (decision 0005 rule 6).
//!
//! Each type checks its value when it is built or deserialized, so a malformed ID can't exist.
//! Opaque IDs ([`Revision`], [`ResourceId`]) may hold any character except control characters and
//! invisible formatting characters (see `OPAQUE_EXCLUDED`), so two IDs that look the same in a
//! log or a review are the same ID.
//! Each type's JSON Schema carries the same limits (`pattern`, `minLength`, `maxLength`,
//! `minimum`), so a reader in another language enforces the same rules.
//!
//! An ID is never used directly as a file or folder name; storage maps it to a safe name, such
//! as a hash or an encoding.

use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroU32;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

/// Why a value isn't a valid identifier. The message names the type and the rule it broke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdError {
    type_name: &'static str,
    reason: String,
}

impl IdError {
    /// The identifier type that refused the value, for example `"ProjectId"`.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}: {}", self.type_name, self.reason)
    }
}

impl std::error::Error for IdError {}

/// The end-of-string anchor every `pattern` ends with: "no character follows". Unlike `$`, it
/// means the very end of the string in Rust's `jsonschema` (fancy-regex), Python's `re` and
/// ECMAScript alike.
macro_rules! end {
    () => {
        r"(?![\s\S])"
    };
}

/// The characters an opaque ID ([`Revision`], [`ResourceId`]) must not contain, as inclusive
/// ranges in ascending order. This one table builds both [`Format::Opaque`]'s check and its JSON
/// Schema `pattern`.
///
/// It holds the control characters (general category Cc), every invisible formatting character
/// (general category Cf, Unicode 15.1, as Python 3.13's `unicodedata.category` reports it), and
/// U+2028 LINE SEPARATOR and U+2029 PARAGRAPH SEPARATOR. Invisible characters, such as a
/// zero-width space or a right-to-left override, can make two different IDs look the same, or one
/// ID look like another, in logs or review (decision 0005 rule 6, Rik, 2026-12-14). Adjacent
/// ranges are merged: U+2028–U+2029 and the Cf range U+202A–U+202E are one entry.
const OPAQUE_EXCLUDED: &[(char, char)] = &[
    ('\u{0000}', '\u{001F}'),   // Cc: C0 controls
    ('\u{007F}', '\u{009F}'),   // Cc: DELETE and C1 controls
    ('\u{00AD}', '\u{00AD}'),   // Cf: soft hyphen
    ('\u{0600}', '\u{0605}'),   // Cf: Arabic number signs
    ('\u{061C}', '\u{061C}'),   // Cf: Arabic letter mark
    ('\u{06DD}', '\u{06DD}'),   // Cf: Arabic end of ayah
    ('\u{070F}', '\u{070F}'),   // Cf: Syriac abbreviation mark
    ('\u{0890}', '\u{0891}'),   // Cf: Arabic pound and piastre marks above
    ('\u{08E2}', '\u{08E2}'),   // Cf: Arabic disputed end of ayah
    ('\u{180E}', '\u{180E}'),   // Cf: Mongolian vowel separator
    ('\u{200B}', '\u{200F}'),   // Cf: zero-width space, joiners, LRM, RLM
    ('\u{2028}', '\u{202E}'), // Zl, Zp: line and paragraph separators; Cf: bidi embeddings and overrides
    ('\u{2060}', '\u{2064}'), // Cf: word joiner, invisible operators
    ('\u{2066}', '\u{206F}'), // Cf: bidi isolates, deprecated format characters
    ('\u{FEFF}', '\u{FEFF}'), // Cf: zero-width no-break space (byte-order mark)
    ('\u{FFF9}', '\u{FFFB}'), // Cf: interlinear annotation characters
    ('\u{110BD}', '\u{110BD}'), // Cf: Kaithi number sign
    ('\u{110CD}', '\u{110CD}'), // Cf: Kaithi number sign above
    ('\u{13430}', '\u{1343F}'), // Cf: Egyptian hieroglyph format controls
    ('\u{1BCA0}', '\u{1BCA3}'), // Cf: shorthand format controls
    ('\u{1D173}', '\u{1D17A}'), // Cf: musical symbol beam, tie, slur and phrase controls
    ('\u{E0001}', '\u{E0001}'), // Cf: language tag
    ('\u{E0020}', '\u{E007F}'), // Cf: tag characters
];

/// Whether an opaque ID must not contain `c`.
fn is_opaque_excluded(c: char) -> bool {
    OPAQUE_EXCLUDED
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}

/// `text` with every character an opaque ID must not contain (`OPAQUE_EXCLUDED`: control
/// characters, line breaks among them, and invisible formatting characters) written as
/// `\u{…}`, for showing text that may come from anyone on one line: it can't move the cursor,
/// hide itself or reorder what is around it.
pub fn escape_invisible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if is_opaque_excluded(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// The regular expression character class that matches one character *not* in
/// [`OPAQUE_EXCLUDED`].
///
/// A code point in the Basic Multilingual Plane is written `\uXXXX`. One above it is written as
/// the character itself: no escape for it means the same in Rust's `jsonschema`, Python's `re`
/// (which has no `\u{...}`) and ECMAScript (where `\U...` doesn't exist). A literal astral
/// character is one code point in all three, given ECMAScript's `u` flag, which JSON Schema
/// validators such as Ajv use. The schema files write it as a JSON `\uXXXX\uXXXX` escape so it
/// stays visible there.
fn opaque_class() -> String {
    let mut class = String::from("[^");
    for &(first, last) in OPAQUE_EXCLUDED {
        push_class_char(&mut class, first);
        if last != first {
            class.push('-');
            push_class_char(&mut class, last);
        }
    }
    class.push(']');
    class
}

fn push_class_char(class: &mut String, c: char) {
    if u32::from(c) <= 0xFFFF {
        class.push_str(&format!("\\u{:04X}", u32::from(c)));
    } else {
        class.push(c);
    }
}

/// The characters a string identifier may contain. Each format has a checker and the regular
/// expression that says the same thing in its JSON Schema; the `schema_files` test in
/// `betterstudio-sdk` checks that the two agree.
#[derive(Debug, Clone, Copy)]
enum Format {
    /// ASCII letters, digits, `_` and `-`, starting with a letter or digit.
    Simple,
    /// Two or more dot-separated [`Format::SnakeCase`] segments.
    DottedName,
    /// A lowercase ASCII letter, then lowercase letters, digits and `_`.
    SnakeCase,
    /// Anything except the characters in [`OPAQUE_EXCLUDED`]: control characters and invisible
    /// formatting characters.
    Opaque,
}

impl Format {
    /// The JSON Schema `pattern` (ECMA-262 regular expression) for this format.
    ///
    /// Each ends with `end!()`, `(?![\s\S])`, not `$`: Python's `re` (and so its `jsonschema`) lets `$` match
    /// before a trailing newline, which would accept `"proj\n"`.
    fn pattern(self) -> String {
        match self {
            Format::Simple => concat!("^[A-Za-z0-9][A-Za-z0-9_-]*", end!()).to_string(),
            Format::DottedName => {
                concat!(r"^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+", end!()).to_string()
            }
            Format::SnakeCase => concat!("^[a-z][a-z0-9_]*", end!()).to_string(),
            Format::Opaque => format!("^{}*{}", opaque_class(), end!()),
        }
    }

    /// Checks `value` against the format; on failure returns why, in words.
    fn check(self, value: &str) -> Result<(), &'static str> {
        let ok = match self {
            Format::Simple => {
                let mut chars = value.chars();
                chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            }
            Format::DottedName => {
                let segments: Vec<&str> = value.split('.').collect();
                segments.len() >= 2 && segments.iter().all(|segment| is_snake_case(segment))
            }
            Format::SnakeCase => is_snake_case(value),
            Format::Opaque => !value.chars().any(is_opaque_excluded),
        };
        if ok {
            return Ok(());
        }
        Err(match self {
            Format::Simple => {
                "must be ASCII letters, digits, '_' and '-', starting with a letter or digit"
            }
            Format::DottedName => {
                "must be two or more dot-separated segments of lowercase letters, digits and '_', \
                 each starting with a letter, such as 'sync.status'"
            }
            Format::SnakeCase => {
                "must be lowercase letters, digits and '_', starting with a letter"
            }
            Format::Opaque => {
                "must not contain control characters, invisible formatting characters (Unicode \
                 category Cf) or U+2028/U+2029"
            }
        })
    }
}

/// A lowercase ASCII letter, then lowercase letters, digits and `_`.
fn is_snake_case(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Checks length (in characters, as JSON Schema counts them) and format.
fn check(
    type_name: &'static str,
    format: Format,
    max_len: usize,
    value: &str,
) -> Result<(), IdError> {
    let error = |reason: String| IdError { type_name, reason };
    let len = value.chars().count();
    if len == 0 {
        return Err(error("must not be empty".to_string()));
    }
    if len > max_len {
        return Err(error(format!(
            "must be at most {max_len} characters, got {len}"
        )));
    }
    format
        .check(value)
        .map_err(|reason| error(reason.to_string()))
}

/// Defines a string identifier type: a checked constructor, `as_str`, `Display`, serde that checks
/// on deserialize, and a JSON Schema with the same limits.
macro_rules! string_id {
    ($name:ident, $format:expr, $max_len:expr, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Longest allowed value, in characters.
            pub const MAX_LEN: usize = $max_len;

            /// Checks `value` and wraps it, or says which rule it broke.
            pub fn parse(value: impl Into<String>) -> Result<Self, IdError> {
                let value = value.into();
                check(stringify!($name), $format, $max_len, &value)?;
                Ok(Self(value))
            }

            /// The identifier as a string.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;

            fn try_from(value: String) -> Result<Self, IdError> {
                Self::parse(value)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn schema_id() -> Cow<'static, str> {
                concat!(module_path!(), "::", stringify!($name)).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({
                    "description": $doc.trim(),
                    "type": "string",
                    "minLength": 1,
                    "maxLength": $max_len,
                    "pattern": $format.pattern(),
                })
            }
        }
    };
}

string_id!(
    ProjectId,
    Format::Simple,
    128,
    " Which project an operation acts on: 1–128 ASCII letters, digits, `_` and `-`, starting with a letter or digit."
);

string_id!(
    SessionId,
    Format::Simple,
    128,
    " Which agent session sent a request (spec §23): 1–128 ASCII letters, digits, `_` and `-`, starting with a letter or digit."
);

string_id!(
    EvidenceId,
    Format::Simple,
    128,
    " An evidence record an operation produced (spec §24): 1–128 ASCII letters, digits, `_` and `-`, starting with a letter or digit."
);

string_id!(
    IdempotencyKey,
    Format::Simple,
    128,
    " A caller-chosen key that makes a retried request apply at most once (spec §13.3): 1–128 ASCII letters, digits, `_` and `-`, starting with a letter or digit."
);

string_id!(
    OperationName,
    Format::DottedName,
    128,
    " An operation's name: two or more dot-separated lowercase segments, each starting with a letter, such as `sync.status` or `animation.contact_analysis`; at most 128 characters."
);

string_id!(
    Revision,
    Format::Opaque,
    256,
    " A revision of a project or resource. Opaque: compare exactly, never parse. 1–256 characters, no control characters or invisible formatting characters (Unicode category Cf, U+2028, U+2029)."
);

string_id!(
    ResourceKind,
    Format::SnakeCase,
    64,
    " The domain a resource ID lives in, such as `file` or `studio_instance`: 1–64 lowercase letters, digits and `_`, starting with a letter."
);

string_id!(
    ResourceId,
    Format::Opaque,
    1024,
    " A resource's stable ID within its kind (spec §23), not a display name: 1–1024 characters, no control characters or invisible formatting characters (Unicode category Cf, U+2028, U+2029)."
);

/// An operation's version: a positive integer. Each operation numbers its own versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct OperationVersion(NonZeroU32);

impl OperationVersion {
    /// Wraps `version`, or fails if it is 0.
    pub fn new(version: u32) -> Result<Self, IdError> {
        NonZeroU32::new(version).map(Self).ok_or_else(|| IdError {
            type_name: "OperationVersion",
            reason: "must be at least 1".to_string(),
        })
    }

    /// The version number.
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<u32> for OperationVersion {
    type Error = IdError;

    fn try_from(version: u32) -> Result<Self, IdError> {
        Self::new(version)
    }
}

impl From<OperationVersion> for u32 {
    fn from(version: OperationVersion) -> u32 {
        version.get()
    }
}

impl fmt::Display for OperationVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.get())
    }
}

impl JsonSchema for OperationVersion {
    fn schema_name() -> Cow<'static, str> {
        "OperationVersion".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::OperationVersion").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "An operation's version: a positive integer. Each operation numbers its own versions.",
            "type": "integer",
            "format": "uint32",
            "minimum": 1,
            "maximum": u32::MAX,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asserts that `parse` refuses `value` and that the message names `type_name`.
    fn assert_refused<T: fmt::Debug>(result: Result<T, IdError>, type_name: &str, value: &str) {
        let err = result.expect_err(&format!("{type_name} must refuse {value:?}"));
        assert_eq!(err.type_name(), type_name);
        assert!(
            err.to_string()
                .starts_with(&format!("invalid {type_name}: ")),
            "{err}"
        );
    }

    #[test]
    fn simple_ids_accept_and_refuse() {
        let too_long = "a".repeat(129);
        let longest = "a".repeat(128);
        let valid = [
            "proj-1",
            "01J9Z3K8Q2W5",
            "0f8e1c2a-9b7d-4e3f-8a1b-2c3d4e5f6a7b",
            "a_b",
            &longest,
        ];
        let invalid = [
            "",
            too_long.as_str(),
            "-lead",
            "_lead",
            "has space",
            "dot.ted",
            "slash/x",
            "é",
            "😀",
            "proj\n",
            "proj\r\n",
        ];
        for value in valid {
            ProjectId::parse(value).unwrap();
            SessionId::parse(value).unwrap();
            EvidenceId::parse(value).unwrap();
            IdempotencyKey::parse(value).unwrap();
        }
        for value in invalid {
            assert_refused(ProjectId::parse(value), "ProjectId", value);
            assert_refused(SessionId::parse(value), "SessionId", value);
            assert_refused(EvidenceId::parse(value), "EvidenceId", value);
            assert_refused(IdempotencyKey::parse(value), "IdempotencyKey", value);
        }
    }

    #[test]
    fn operation_name_accepts_dotted_lowercase() {
        for value in [
            "sync.status",
            "animation.contact_analysis",
            "a.b.c",
            "test2.run_3",
        ] {
            assert_eq!(OperationName::parse(value).unwrap().as_str(), value);
        }
    }

    #[test]
    fn operation_name_refuses_bad_shapes() {
        let too_long = format!("a.{}", "b".repeat(127));
        for value in [
            "",
            "sync",
            "Sync.Status",
            "sync..status",
            ".sync",
            "sync.",
            "sync.2fast",
            "sync._x",
            "sync-status.x",
            "sync status.x",
            too_long.as_str(),
        ] {
            assert_refused(OperationName::parse(value), "OperationName", value);
        }
        // 128 characters is the limit.
        OperationName::parse(format!("a.{}", "b".repeat(126))).unwrap();
    }

    #[test]
    fn revision_is_opaque_but_bounded() {
        for value in [
            "r1",
            "git:3f2a9c",
            "studio 42 / place 7",
            "é∑",
            &"x".repeat(256),
        ] {
            Revision::parse(value).unwrap();
        }
        let too_long = "x".repeat(257);
        for value in [
            "",
            too_long.as_str(),
            "line\nbreak",
            "r1\n",
            "tab\there",
            "nul\0",
            "del\u{7f}",
            "c1\u{85}",
        ] {
            assert_refused(Revision::parse(value), "Revision", value);
        }
    }

    #[test]
    fn resource_kind_is_snake_case() {
        for value in ["file", "studio_instance", "x2"] {
            ResourceKind::parse(value).unwrap();
        }
        let too_long = "a".repeat(65);
        for value in [
            "",
            too_long.as_str(),
            "File",
            "2d",
            "_x",
            "studio-instance",
            "a.b",
        ] {
            assert_refused(ResourceKind::parse(value), "ResourceKind", value);
        }
    }

    #[test]
    fn resource_id_is_opaque_but_bounded() {
        for value in [
            "src/Server/Main.server.luau",
            "{6F1A0C2B-...}",
            &"x".repeat(1024),
        ] {
            ResourceId::parse(value).unwrap();
        }
        let too_long = "x".repeat(1025);
        for value in ["", too_long.as_str(), "a\rb", "\u{1b}[31m"] {
            assert_refused(ResourceId::parse(value), "ResourceId", value);
        }
    }

    #[test]
    fn opaque_excluded_table_is_sorted_and_merged() {
        for &(first, last) in OPAQUE_EXCLUDED {
            assert!(first <= last, "{first:?}..={last:?} is backwards");
        }
        for pair in OPAQUE_EXCLUDED.windows(2) {
            let (_, last) = pair[0];
            let (next, _) = pair[1];
            // Ascending, not overlapping, and not adjacent (adjacent ranges are merged).
            assert!(
                u32::from(last) + 1 < u32::from(next),
                "{last:?} and {next:?} overlap, touch or are out of order"
            );
        }
        // 65 Cc + 170 Cf (Unicode 15.1, Python 3.13 `unicodedata.category`) + U+2028, U+2029.
        let total: u32 = OPAQUE_EXCLUDED
            .iter()
            .map(|&(first, last)| u32::from(last) - u32::from(first) + 1)
            .sum();
        assert_eq!(total, 65 + 170 + 2);
    }

    #[test]
    fn opaque_ids_refuse_every_excluded_character() {
        for &(first, last) in OPAQUE_EXCLUDED {
            for c in first..=last {
                let value = format!("r{c}1");
                assert_refused(Revision::parse(value.as_str()), "Revision", &value);
                assert_refused(ResourceId::parse(value.as_str()), "ResourceId", &value);
            }
            // The allowed neighbours on each side (where they exist and are not excluded).
            let before = u32::from(first).checked_sub(1).and_then(char::from_u32);
            let after = char::from_u32(u32::from(last) + 1);
            for c in [before, after].into_iter().flatten() {
                if !is_opaque_excluded(c) {
                    Revision::parse(format!("r{c}1")).unwrap();
                    ResourceId::parse(format!("r{c}1")).unwrap();
                }
            }
        }
        // Cross-check with literals, independent of the table's own ranges.
        for c in [
            '\u{AD}',    // soft hyphen
            '\u{200B}',  // zero-width space
            '\u{200E}',  // left-to-right mark
            '\u{202E}',  // right-to-left override
            '\u{2028}',  // line separator
            '\u{2029}',  // paragraph separator
            '\u{2066}',  // left-to-right isolate
            '\u{FEFF}',  // zero-width no-break space
            '\u{E0001}', // language tag
            '\u{E007F}', // cancel tag
        ] {
            assert!(is_opaque_excluded(c), "{c:?}");
            let value = format!("r{c}1");
            assert_refused(Revision::parse(value.as_str()), "Revision", &value);
        }
        for value in [
            "r1😀",
            "\u{A0}",
            "\u{2027}",
            "\u{202F}",
            "\u{E0000}x",
            "中文",
        ] {
            Revision::parse(value).unwrap();
            ResourceId::parse(value).unwrap();
        }
        let err = Revision::parse("r\u{202E}1").unwrap_err();
        assert!(err.to_string().contains("invisible formatting"), "{err}");
    }

    #[test]
    fn escape_invisible_shows_exactly_what_an_opaque_id_refuses() {
        assert_eq!(
            escape_invisible("a\u{1b}[2K\r\nb\u{9b}1A\u{202e}c\u{e0041}\u{200b}"),
            r"a\u{1b}[2K\u{d}\u{a}b\u{9b}1A\u{202e}c\u{e0041}\u{200b}"
        );
        for plain in ["", "src/Tür 1/a\\b.luau", "中文 😀 \u{a0}", r"\u{1b}"] {
            assert_eq!(escape_invisible(plain), plain);
        }
        for &(first, last) in OPAQUE_EXCLUDED {
            for c in first..=last {
                let shown = escape_invisible(&c.to_string());
                assert!(!shown.chars().any(is_opaque_excluded), "{c:?}: {shown:?}");
            }
        }
    }

    #[test]
    fn opaque_pattern_escapes_the_basic_plane_and_keeps_astral_literals() {
        let pattern = Format::Opaque.pattern();
        assert!(pattern.starts_with(r"^[^\u0000-\u001F\u007F-\u009F\u00AD"));
        assert!(pattern.contains(r"\u2028-\u202E"));
        assert!(pattern.contains("\u{E0001}\u{E0020}-\u{E007F}]*"));
        assert!(pattern.ends_with(end!()));
    }

    #[test]
    fn length_counts_characters_not_bytes() {
        // 256 two-byte characters: 512 bytes, but within the 256-character limit.
        Revision::parse("é".repeat(256)).unwrap();
    }

    #[test]
    fn operation_version_refuses_zero() {
        assert_refused(OperationVersion::new(0), "OperationVersion", "0");
        assert_eq!(OperationVersion::new(1).unwrap().get(), 1);
        assert_eq!(OperationVersion::new(u32::MAX).unwrap().get(), u32::MAX);
    }

    #[test]
    fn deserializing_a_bad_id_names_the_type() {
        let err = serde_json::from_str::<OperationName>("\"Sync.Status\"").unwrap_err();
        assert!(err.to_string().contains("invalid OperationName"), "{err}");
        let err = serde_json::from_str::<ProjectId>("\"\"").unwrap_err();
        assert!(err.to_string().contains("invalid ProjectId"), "{err}");
        let err = serde_json::from_str::<OperationVersion>("0").unwrap_err();
        assert!(
            err.to_string().contains("invalid OperationVersion"),
            "{err}"
        );
    }

    #[test]
    fn ids_serialize_as_plain_json_values() {
        let name = OperationName::parse("sync.status").unwrap();
        assert_eq!(serde_json::to_string(&name).unwrap(), "\"sync.status\"");
        let back: OperationName = serde_json::from_str("\"sync.status\"").unwrap();
        assert_eq!(back, name);
        let version = OperationVersion::new(3).unwrap();
        assert_eq!(serde_json::to_string(&version).unwrap(), "3");
    }

    #[test]
    fn schemas_carry_the_limits() {
        let schema = schemars::schema_for!(OperationName).to_value();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["minLength"], 1);
        assert_eq!(schema["maxLength"], 128);
        assert_eq!(schema["pattern"], Format::DottedName.pattern());
        let schema = schemars::schema_for!(Revision).to_value();
        assert_eq!(schema["maxLength"], 256);
        assert_eq!(schema["pattern"], Format::Opaque.pattern());
        let schema = schemars::schema_for!(OperationVersion).to_value();
        assert_eq!(schema["type"], "integer");
        assert_eq!(schema["minimum"], 1);
    }
}
