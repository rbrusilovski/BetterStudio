//! The one diff helper (decision 0011 rule 4): which properties changed between two property
//! maps, and the 1 KiB rule for values 1.11 adds to an output or a report (rule 12).
//!
//! A property **changed** if it is present in one map and not the other, or both have it and
//! the values aren't [`luau::same`] (numbers within float32 precision, arrays and objects member
//! by member, everything else exactly). Two maps that are `==` have no changed property, so every
//! decision 1.3–1.7 made for equal maps stands. Every place in the adapter that compares property
//! maps goes through [`diff`], never a hand comparison.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::luau;

/// The most property names a warning or a report's `other_changed` lists (decision 0011 rules 8
/// to 10); the rest are counted.
pub const MAX_NAMES: usize = 20;

/// The longest compact JSON serialisation, in bytes, a value 1.11 adds to an output or a report
/// may have before [`digest_long_value`] replaces it (decision 0011 rule 12).
pub const LONG_VALUE_BYTES: usize = 1024;

/// One property that changed between two maps.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangedProperty {
    /// The property, as the map names it (a `CFrame` is `<name>.Position` and `<name>.Rotation`).
    pub property: String,
    /// Its value in the first map; `None` if it wasn't there.
    pub before: Option<Value>,
    /// Its value in the second map; `None` if it is gone.
    pub after: Option<Value>,
}

/// The properties that changed between two maps, sorted by name (bytes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changed {
    /// Each changed property, sorted by name.
    pub properties: Vec<ChangedProperty>,
}

impl Changed {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty()
    }

    /// The changed properties' names, sorted.
    pub fn names(&self) -> Vec<&str> {
        self.properties
            .iter()
            .map(|p| p.property.as_str())
            .collect()
    }

    /// Splits the changed names into those a write of `written` touches (see [`touches`]) and
    /// the rest, each sorted.
    pub fn split_by<'a>(
        &'a self,
        written: impl IntoIterator<Item = &'a str> + Clone,
    ) -> (Vec<&'a str>, Vec<&'a str>) {
        self.names()
            .into_iter()
            .partition(|key| written.clone().into_iter().any(|w| touches(w, key)))
    }
}

/// Every property that changed between `before` and `after` (decision 0011 rule 4), sorted by
/// name.
pub fn diff(before: &Map<String, Value>, after: &Map<String, Value>) -> Changed {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let properties = names
        .into_iter()
        .filter_map(|name| {
            let (b, a) = (before.get(name), after.get(name));
            let same = match (b, a) {
                (Some(b), Some(a)) => luau::same(b, a),
                _ => false,
            };
            (!same).then(|| ChangedProperty {
                property: name.clone(),
                before: b.cloned(),
                after: a.cloned(),
            })
        })
        .collect();
    Changed { properties }
}

/// Whether a write of property `written` touches the map's key `key`: the key itself, or one of
/// its parts as `inspect_instance` names them (a `CFrame` is `<name>.Position` and
/// `<name>.Rotation`).
pub fn touches(written: &str, key: &str) -> bool {
    key == written
        || key
            .strip_prefix(written)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// `names`, at most [`MAX_NAMES`] of them, joined with commas, then "and N more" when there were
/// more: how a warning or a message lists properties (decision 0011 rules 8 and 9).
pub fn list_names(names: &[&str]) -> String {
    let shown = names.len().min(MAX_NAMES);
    let mut text = names[..shown].join(", ");
    if names.len() > shown {
        text.push_str(&format!(" and {} more", names.len() - shown));
    }
    text
}

/// A value 1.11 adds to an output or a report, through the 1 KiB rule (decision 0011 rule 12):
/// returned unchanged when its compact JSON serialisation is at most [`LONG_VALUE_BYTES`] bytes;
/// a longer one is never repeated in full.
///
/// A longer value becomes `{"sha256": "<64 lowercase hex>", "bytes": n}`: the SHA-256 of that
/// serialisation and its length in bytes, so two long values can still be told equal or not
/// without repeating either. This function is the only place that decides it.
pub fn digest_long_value(value: &Value) -> Value {
    let serialised = serde_json::to_vec(value).expect("a JSON value serialises");
    if serialised.len() <= LONG_VALUE_BYTES {
        return value.clone();
    }
    json!({ "sha256": sha256_hex(&serialised), "bytes": serialised.len() })
}

/// The SHA-256 of `bytes`, as 64 lowercase hex digits.
fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn history_diff_of_equal_maps_is_empty() {
        let a = map(&[("Transparency", json!(0.5)), ("Name", json!("A"))]);
        assert!(diff(&a, &a.clone()).is_empty());
        assert!(diff(&Map::new(), &Map::new()).is_empty());
    }

    #[test]
    fn history_float32_rounding_isnt_a_change() {
        let a = map(&[("Transparency", json!(0.3))]);
        let b = map(&[("Transparency", json!(0.30000001192092896))]);
        assert!(diff(&a, &b).is_empty());
        let c = map(&[("Transparency", json!(0.31))]);
        assert_eq!(diff(&a, &c).names(), ["Transparency"]);
    }

    #[test]
    fn history_a_property_in_one_map_only_is_a_change() {
        let a = map(&[("Color", json!("1, 0, 0")), ("Size", json!("4, 1, 2"))]);
        let b = map(&[("Size", json!("4, 1, 2")), ("Anchored", json!(true))]);
        let changed = diff(&a, &b);
        assert_eq!(
            changed.properties,
            [
                ChangedProperty {
                    property: "Anchored".into(),
                    before: None,
                    after: Some(json!(true)),
                },
                ChangedProperty {
                    property: "Color".into(),
                    before: Some(json!("1, 0, 0")),
                    after: None,
                },
            ]
        );
    }

    #[test]
    fn history_changes_are_sorted_by_name_with_both_values() {
        let a = map(&[("b", json!(1)), ("a", json!("x")), ("c", json!(true))]);
        let b = map(&[("b", json!(2)), ("a", json!("y")), ("c", json!(true))]);
        let changed = diff(&a, &b);
        assert_eq!(changed.names(), ["a", "b"]);
        assert_eq!(changed.properties[1].before, Some(json!(1)));
        assert_eq!(changed.properties[1].after, Some(json!(2)));
    }

    #[test]
    fn history_split_by_written_properties_covers_cframe_parts() {
        let a = map(&[
            ("CFrame.Position", json!("0, 0, 0")),
            ("Color", json!("1, 0, 0")),
            ("Size", json!("1, 1, 1")),
            ("SizeX", json!(1)),
        ]);
        let b = map(&[
            ("CFrame.Position", json!("0, 1, 0")),
            ("Color", json!("0, 1, 0")),
            ("Size", json!("2, 1, 1")),
            ("SizeX", json!(2)),
        ]);
        let changed = diff(&a, &b);
        let (written, others) = changed.split_by(["CFrame", "Size"]);
        assert_eq!(written, ["CFrame.Position", "Size"]);
        assert_eq!(others, ["Color", "SizeX"]);
    }

    #[test]
    fn history_names_list_stops_at_twenty() {
        let names: Vec<String> = (0..23).map(|i| format!("P{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let text = list_names(&refs);
        assert!(text.starts_with("P00, P01"), "{text}");
        assert!(text.ends_with("P19 and 3 more"), "{text}");
        assert_eq!(list_names(&["A", "B"]), "A, B");
    }

    #[test]
    fn digest_long_value_keeps_short_values_and_hides_long_ones() {
        let short = json!("x".repeat(LONG_VALUE_BYTES - 2));
        assert_eq!(serde_json::to_vec(&short).unwrap().len(), LONG_VALUE_BYTES);
        assert_eq!(digest_long_value(&short), short);
        // The serialisation is `"` + 1023 `y` + `"`, 1025 bytes. The expected digest was
        // computed outside Rust: `printf '"%s"' "$(printf 'y%.0s' $(seq 1023))" | sha256sum`.
        let long = json!("y".repeat(LONG_VALUE_BYTES - 1));
        let hidden = digest_long_value(&long);
        assert_eq!(
            hidden,
            json!({
                "sha256": "96f3966612695505442060fce217fd557edeb2c4c0bfce26e24c9f6777c9b93a",
                "bytes": LONG_VALUE_BYTES + 1,
            })
        );
        assert!(!hidden.to_string().contains("yyyy"));
        // Equal long values digest equal, different ones don't.
        assert_eq!(digest_long_value(&long), hidden);
        assert_ne!(
            digest_long_value(&json!("z".repeat(LONG_VALUE_BYTES - 1)))["sha256"],
            hidden["sha256"]
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(digest_long_value(&json!(0.5)), json!(0.5));
    }
}
