//! Typed identifiers the envelope carries (decision 0005 rule 6).
//!
//! Each type checks its value when it is built or deserialized, so a malformed ID can't exist.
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
    /// Anything except control characters.
    Opaque,
}

impl Format {
    /// The JSON Schema `pattern` (ECMA-262 regular expression) for this format.
    ///
    /// Each ends with `end!()`, `(?![\s\S])`, not `$`: Python's `re` (and so its `jsonschema`) lets `$` match
    /// before a trailing newline, which would accept `"proj\n"`.
    fn pattern(self) -> &'static str {
        match self {
            Format::Simple => concat!("^[A-Za-z0-9][A-Za-z0-9_-]*", end!()),
            Format::DottedName => concat!(r"^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+", end!()),
            Format::SnakeCase => concat!("^[a-z][a-z0-9_]*", end!()),
            Format::Opaque => concat!(r"^[^\u0000-\u001F\u007F-\u009F]*", end!()),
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
            Format::Opaque => !value.chars().any(char::is_control),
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
            Format::Opaque => "must not contain control characters",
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
    " A revision of a project or resource. Opaque: compare exactly, never parse. 1–256 characters, no control characters."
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
    " A resource's stable ID within its kind (spec §23), not a display name: 1–1024 characters, no control characters."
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
