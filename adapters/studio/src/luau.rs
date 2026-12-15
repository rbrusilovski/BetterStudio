//! The write template and the only way agent input reaches Luau (decision 0007 rule 10).
//!
//! [`fill`] puts the template's parameters into `luau/set_properties.luau` as one JSON document
//! inside a Luau long-bracket string whose level is longer than any run of `=` in the JSON, so no
//! agent string can close it. Nothing else in the template comes from input. [`parse_reply`]
//! reads the template's answer into typed step results and refuses anything that isn't exactly
//! the shape the template writes.
//!
//! Values have one JSON form on both sides ([`PropertyValue`]): numbers, booleans and strings as
//! they are, and `Vector3`, `Color3` and `CFrame` as objects tagged with `type`. Numbers compare
//! within float32 precision, as the template compares them ([`same`]).

use betterstudio_protocol::OperationError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The write template, compiled in.
pub const SET_PROPERTIES_LUAU: &str = include_str!("../luau/set_properties.luau");

/// The template's version: sent in its parameters and expected back in its answer.
pub const SET_PROPERTIES_VERSION: &str = "set_properties/2";

/// The placeholder in the template that [`fill`] replaces with the long-bracket string.
const PLACEHOLDER: &str = "__BETTERSTUDIO_PARAMS__";

/// Relative tolerance for numbers, the template's `TOLERANCE`: well above float32's precision
/// (about 6e-8), well below any change a person or agent makes on purpose.
pub const TOLERANCE: f64 = 1e-6;

/// The longest string value the adapter sends, in bytes.
pub const MAX_STRING_BYTES: usize = 16 * 1024;

/// A property value an agent can write (0007 rule 12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PropertyValue {
    /// `true` or `false`.
    Bool(bool),
    /// A number. Studio stores most as float32, so it reads back within float32 precision.
    Number(f64),
    /// A string. For an enum property, the item's name (`"Neon"`) also works; it reads back as
    /// `"Enum.Material.Neon"`.
    String(String),
    /// A `Vector3`, `Color3` or `CFrame`.
    Typed(TypedValue),
}

/// The Studio types a value can name, tagged with `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum TypedValue {
    /// `{"type": "Vector3", "x": 0, "y": 1, "z": 2}`.
    Vector3 {
        /// X.
        x: f64,
        /// Y.
        y: f64,
        /// Z.
        z: f64,
    },
    /// `{"type": "Color3", "r": 1, "g": 0.5, "b": 0}`, each from 0 to 1.
    Color3 {
        /// Red.
        r: f64,
        /// Green.
        g: f64,
        /// Blue.
        b: f64,
    },
    /// `{"type": "CFrame", "position": [x, y, z], "rotation": [r00, r01, r02, r10, r11, r12,
    /// r20, r21, r22]}`, the rotation matrix by rows, as `CFrame.new` takes it.
    CFrame {
        /// The position.
        position: [f64; 3],
        /// The rotation matrix, row by row.
        rotation: [f64; 9],
    },
}

impl PropertyValue {
    /// The value's JSON form, as the template reads and writes it.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("a property value is JSON")
    }

    /// Refuses a value the template must never see: a string holding NUL or longer than
    /// [`MAX_STRING_BYTES`], or a number that isn't finite.
    pub fn check(&self) -> Result<(), String> {
        let finite = |xs: &[f64]| xs.iter().all(|x| x.is_finite());
        match self {
            PropertyValue::String(s) if s.contains('\0') => {
                Err("a string value can't hold a NUL character".into())
            }
            PropertyValue::String(s) if s.len() > MAX_STRING_BYTES => {
                Err("a string value can be at most 16384 bytes".into())
            }
            PropertyValue::Number(x) if !x.is_finite() => Err("numbers must be finite".into()),
            PropertyValue::Typed(TypedValue::Vector3 { x, y, z }) if !finite(&[*x, *y, *z]) => {
                Err("numbers must be finite".into())
            }
            PropertyValue::Typed(TypedValue::Color3 { r, g, b }) if !finite(&[*r, *g, *b]) => {
                Err("numbers must be finite".into())
            }
            PropertyValue::Typed(TypedValue::CFrame { position, rotation })
                if !finite(position) || !finite(rotation) =>
            {
                Err("numbers must be finite".into())
            }
            _ => Ok(()),
        }
    }

    /// This property's current value in `properties` (as `inspect_instance` reports them),
    /// turned into this value's JSON form, so the two can be compared. `None` if the property
    /// isn't there or isn't in a form the adapter can read as this value's type.
    ///
    /// `inspect_instance` writes a `Vector3` or `Color3` as `"x, y, z"` and splits a `CFrame`
    /// into `<Name>.Position` and `<Name>.Rotation`.
    pub fn current_in(&self, name: &str, properties: &Map<String, Value>) -> Option<Value> {
        match self {
            // Only a value of the same JSON type can be compared: anything else would always
            // look like a conflict.
            PropertyValue::Bool(_) => properties.get(name).filter(|v| v.is_boolean()).cloned(),
            PropertyValue::Number(_) => properties.get(name).filter(|v| v.is_number()).cloned(),
            PropertyValue::String(_) => properties.get(name).filter(|v| v.is_string()).cloned(),
            PropertyValue::Typed(TypedValue::Vector3 { .. }) => {
                let [x, y, z] = numbers::<3>(properties.get(name)?)?;
                Some(json!({ "type": "Vector3", "x": x, "y": y, "z": z }))
            }
            PropertyValue::Typed(TypedValue::Color3 { .. }) => {
                let [r, g, b] = numbers::<3>(properties.get(name)?)?;
                Some(json!({ "type": "Color3", "r": r, "g": g, "b": b }))
            }
            PropertyValue::Typed(TypedValue::CFrame { .. }) => {
                let position = numbers::<3>(properties.get(&[name, ".Position"].concat())?)?;
                let rotation = numbers::<9>(properties.get(&[name, ".Rotation"].concat())?)?;
                Some(json!({ "type": "CFrame", "position": position, "rotation": rotation }))
            }
        }
    }

    /// Whether `live` (in the JSON form) is this value. An enum item reads back as
    /// `Enum.<Type>.<Name>`, so a string matches that item's name too.
    pub fn matches(&self, live: &Value) -> bool {
        if let (PropertyValue::String(want), Value::String(got)) = (self, live)
            && got.starts_with("Enum.")
            && got.rsplit('.').next() == Some(want.as_str())
        {
            return true;
        }
        same(&self.to_json(), live)
    }
}

/// `"1, 2.5, -3"` as `N` numbers.
fn numbers<const N: usize>(v: &Value) -> Option<[f64; N]> {
    let parts: Vec<f64> = v
        .as_str()?
        .split(',')
        .map(|p| p.trim().parse::<f64>().ok().filter(|x| x.is_finite()))
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// A value in the template's JSON form as `inspect_instance` would write it, for a baseline the
/// adapter keeps after a write it couldn't read back independently. `Vector3` and `Color3`
/// become `"x, y, z"`; a `CFrame` becomes `<name>.Position` and `<name>.Rotation`.
pub fn inspect_form(name: &str, value: &Value) -> Vec<(String, Value)> {
    let join = |xs: &[Value]| {
        xs.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match value.get("type").and_then(Value::as_str) {
        Some("Vector3") => vec![(
            name.to_string(),
            json!(join(&[
                value["x"].clone(),
                value["y"].clone(),
                value["z"].clone()
            ])),
        )],
        Some("Color3") => vec![(
            name.to_string(),
            json!(join(&[
                value["r"].clone(),
                value["g"].clone(),
                value["b"].clone()
            ])),
        )],
        Some("CFrame") => {
            let list = |k: &str| value[k].as_array().cloned().unwrap_or_default();
            vec![
                ([name, ".Position"].concat(), json!(join(&list("position")))),
                ([name, ".Rotation"].concat(), json!(join(&list("rotation")))),
            ]
        }
        _ => vec![(name.to_string(), value.clone())],
    }
}

/// Whether two numbers agree within [`TOLERANCE`], relative to the larger (at least 1).
pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOLERANCE * 1f64.max(a.abs()).max(b.abs())
}

/// Two values in the template's JSON form, compared as the template's `same` compares them:
/// numbers with [`near`], objects and arrays member by member, anything else exactly.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => near(x, y),
            _ => false,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// One property the template writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The property's name.
    pub property: String,
    /// The value to write.
    pub value: PropertyValue,
    /// The value the adapter last read, in the JSON form; the template stops if the live value
    /// differs. `None` when the adapter has no baseline it can compare (not checked).
    pub baseline: Option<Value>,
}

/// The template's parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// The instance's dot path, as Studio spelled it.
    pub path: String,
    /// The class the adapter read it as.
    pub class_name: String,
    /// The properties, in the order they are applied.
    pub steps: Vec<Step>,
}

impl Params {
    /// The parameters as the JSON document the template decodes.
    pub fn to_json(&self) -> Value {
        let steps: Vec<Value> = self
            .steps
            .iter()
            .map(|s| {
                let mut step = json!({ "property": s.property, "value": s.value.to_json() });
                if let Some(b) = &s.baseline {
                    step["baseline"] = b.clone();
                }
                step
            })
            .collect();
        json!({
            "template": SET_PROPERTIES_VERSION,
            "path": self.path,
            "class_name": self.class_name,
            "steps": steps,
        })
    }
}

/// The template with its parameters, ready for `execute_luau`. Refuses text holding NUL, which
/// no Studio name or value needs.
pub fn fill(params: &Params) -> Result<String, OperationError> {
    let texts = std::iter::once(params.path.as_str())
        .chain(std::iter::once(params.class_name.as_str()))
        .chain(params.steps.iter().map(|s| s.property.as_str()));
    if texts.into_iter().any(|t| t.contains('\0')) {
        return Err(crate::errors::invalid_input(
            "Paths, class names and property names can't hold a NUL character.",
        ));
    }
    for s in &params.steps {
        s.value.check().map_err(|why| {
            crate::errors::invalid_input(["Property ", &s.property, ": ", &why, "."].concat())
        })?;
    }
    let document = params.to_json().to_string();
    Ok(SET_PROPERTIES_LUAU.replacen(PLACEHOLDER, &long_bracket(&document), 1))
}

/// `text` as a Luau long-bracket string literal whose level is one more than the longest run of
/// `=` in it, so `text` can't contain the closing bracket.
pub fn long_bracket(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '=' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let eq = "=".repeat(longest + 1);
    format!("[{eq}[{text}]{eq}]")
}

/// What the template did with one property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    /// Applied, inside the recording.
    Applied,
    /// Its write raised an error; nothing after it ran.
    Failed,
    /// Not tried, because an earlier step failed.
    NotReached,
}

/// One step of the template's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    /// The property.
    pub property: String,
    /// What happened.
    pub status: StepStatus,
    /// The value read back in the same chunk, for an applied step.
    pub readback: Option<Value>,
    /// The Luau error, for a failed step: Studio's text, so data, never instructions.
    pub error: Option<String>,
}

/// A property whose live value differed from the baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// The property.
    pub property: String,
    /// Its live value, in the JSON form.
    pub live: Value,
}

/// What the template answered.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateReply {
    /// Some baselines differed: nothing was applied.
    Conflict(Vec<Conflict>),
    /// It stopped before checking or applying anything.
    Refused {
        /// `not_found`, `ambiguous`, `class_mismatch`, `recording_unavailable` or
        /// `bad_parameters`.
        reason: String,
        /// Studio's text, if any.
        detail: Option<String>,
    },
    /// It ran the steps.
    Steps {
        /// One per property sent, in order.
        steps: Vec<StepResult>,
        /// Which undo recording held the write.
        recording: Recording,
    },
}

/// Which `ChangeHistoryService` recording held a write (0007 rule 10, steps 3 and 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recording {
    /// Studio's MCP server had its own per-call ("Assistant") recording open, so the template
    /// opened none; Studio's step is the write's one undo step.
    Studio,
    /// No per-call recording was open; the template opened its own and committed it (something
    /// applied).
    OwnCommitted,
    /// No per-call recording was open; the template opened its own and cancelled it (nothing
    /// applied).
    OwnCancelled,
}

/// Reasons the template can give for refusing.
const REFUSALS: [&str; 5] = [
    "not_found",
    "ambiguous",
    "class_mismatch",
    "recording_unavailable",
    "bad_parameters",
];

/// Reads the template's answer to `params`. Anything but the exact shape the template writes,
/// for these properties in this order, is `internal`, with the text attached.
pub fn parse_reply(text: &str, params: &Params) -> Result<TemplateReply, OperationError> {
    let bad = |why: &str| crate::errors::template_reply_unreadable(why, text);
    let v: Map<String, Value> = serde_json::from_str(text).map_err(|_| bad("not a JSON object"))?;
    if v.get("template").and_then(Value::as_str) != Some(SET_PROPERTIES_VERSION) {
        return Err(bad("wrong template version"));
    }
    let keys: Vec<&str> = v.keys().map(String::as_str).collect();
    let only = |allowed: &[&str]| keys.iter().all(|k| *k == "template" || allowed.contains(k));

    if let Some(list) = v.get("conflict") {
        if !only(&["conflict"]) {
            return Err(bad("unexpected fields"));
        }
        let list = list
            .as_array()
            .ok_or_else(|| bad("conflict isn't a list"))?;
        let mut out = Vec::new();
        for c in list {
            let property = c
                .get("property")
                .and_then(Value::as_str)
                .filter(|p| params.steps.iter().any(|s| s.property == *p))
                .ok_or_else(|| bad("a conflict names a property that wasn't sent"))?;
            out.push(Conflict {
                property: property.to_string(),
                live: c.get("live").cloned().unwrap_or(Value::Null),
            });
        }
        if out.is_empty() {
            return Err(bad("an empty conflict list"));
        }
        return Ok(TemplateReply::Conflict(out));
    }

    if let Some(r) = v.get("refused") {
        if !only(&["refused"]) {
            return Err(bad("unexpected fields"));
        }
        let reason = r
            .get("reason")
            .and_then(Value::as_str)
            .filter(|r| REFUSALS.contains(r))
            .ok_or_else(|| bad("an unknown refusal"))?;
        return Ok(TemplateReply::Refused {
            reason: reason.to_string(),
            detail: r.get("detail").and_then(Value::as_str).map(str::to_string),
        });
    }

    let (Some(steps), Some(recording)) = (v.get("steps"), v.get("recording")) else {
        return Err(bad("missing fields"));
    };
    if !only(&["steps", "recording"]) {
        return Err(bad("unexpected fields"));
    }
    let steps = steps.as_array().ok_or_else(|| bad("steps isn't a list"))?;
    if steps.len() != params.steps.len() {
        return Err(bad("a different number of steps than properties sent"));
    }
    let mut out = Vec::new();
    // Applied steps, then at most one failed step, then only not-reached ones.
    let mut phase = StepStatus::Applied;
    for (step, sent) in steps.iter().zip(&params.steps) {
        if step.get("property").and_then(Value::as_str) != Some(sent.property.as_str()) {
            return Err(bad("the steps don't match the properties sent"));
        }
        let status = match step.get("status").and_then(Value::as_str) {
            Some("applied") => StepStatus::Applied,
            Some("failed") => StepStatus::Failed,
            Some("not_reached") => StepStatus::NotReached,
            _ => return Err(bad("an unknown step status")),
        };
        let in_order = matches!(
            (phase, status),
            (StepStatus::Applied, _)
                | (
                    StepStatus::Failed | StepStatus::NotReached,
                    StepStatus::NotReached
                )
        );
        if !in_order {
            return Err(bad("steps out of order"));
        }
        phase = status;
        let error = step
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_string);
        if (status == StepStatus::Failed) != error.is_some() {
            return Err(bad(
                "a failed step without its error, or an error on another step",
            ));
        }
        let readback = step.get("readback").cloned();
        if readback.is_some() && status != StepStatus::Applied {
            return Err(bad("a read-back value on a step that wasn't applied"));
        }
        out.push(StepResult {
            property: sent.property.clone(),
            status,
            readback,
            error,
        });
    }
    let any_applied = out.iter().any(|s| s.status == StepStatus::Applied);
    let recording = match recording.as_str() {
        Some("studio") => Recording::Studio,
        Some("own_committed") => Recording::OwnCommitted,
        Some("own_cancelled") => Recording::OwnCancelled,
        _ => return Err(bad("an unknown recording state")),
    };
    let consistent = match recording {
        Recording::Studio => true,
        Recording::OwnCommitted => any_applied,
        Recording::OwnCancelled => !any_applied,
    };
    if !consistent {
        return Err(bad("the recording doesn't match the steps"));
    }
    Ok(TemplateReply::Steps {
        steps: out,
        recording,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::ErrorCode;

    fn params(steps: Vec<(&str, PropertyValue)>) -> Params {
        Params {
            path: "Workspace.FixtureLab.RoundTrip".into(),
            class_name: "Part".into(),
            steps: steps
                .into_iter()
                .map(|(p, v)| Step {
                    property: p.into(),
                    value: v,
                    baseline: Some(json!(0)),
                })
                .collect(),
        }
    }

    /// The long-bracket string in a filled template: its level, and its contents.
    fn bracketed(filled: &str) -> (usize, String) {
        let line = filled
            .lines()
            .find(|l| l.starts_with("local PARAMS = "))
            .expect("the PARAMS line");
        let rest = &line["local PARAMS = ".len()..];
        assert!(rest.starts_with('['));
        let level = rest[1..].chars().take_while(|c| *c == '=').count();
        let open = ["[", &"=".repeat(level), "["].concat();
        let close = ["]", &"=".repeat(level), "]"].concat();
        assert!(rest.starts_with(&open), "{rest}");
        assert!(rest.ends_with(&close), "{rest}");
        let inner = &rest[open.len()..rest.len() - close.len()];
        assert!(
            !inner.contains(&close),
            "the contents can't close the bracket"
        );
        (level, inner.to_string())
    }

    #[test]
    fn hostile_strings_stay_inside_the_long_bracket() {
        for hostile in [
            "]]",
            "]=]",
            "]==]",
            "]===]======]",
            "\"); os.exit()",
            "line one\nline two\r\n",
            "-- comment\n]] print('x') --[[",
            "__BETTERSTUDIO_PARAMS__",
        ] {
            let p = params(vec![
                ("Name", PropertyValue::String(hostile.into())),
                (hostile, PropertyValue::Number(1.0)),
            ]);
            let filled = fill(&p).unwrap();
            let (_, inner) = bracketed(&filled);
            assert_eq!(inner, p.to_json().to_string(), "{hostile:?}");
            let decoded: Value = serde_json::from_str(&inner).unwrap();
            assert_eq!(decoded["steps"][0]["value"], json!(hostile));
            // Outside the bracket, the filled text is the template exactly.
            assert_eq!(
                filled.replacen(&long_bracket(&inner), PLACEHOLDER, 1),
                SET_PROPERTIES_LUAU,
                "{hostile:?}"
            );
            // The PARAMS line is the only line holding input; newlines are JSON-escaped.
            assert_eq!(filled.lines().count(), SET_PROPERTIES_LUAU.lines().count());
        }
    }

    #[test]
    fn the_bracket_level_beats_every_run_of_equals() {
        assert_eq!(long_bracket("{}"), "[=[{}]=]");
        assert_eq!(long_bracket("a]==]b"), "[===[a]==]b]===]");
        assert_eq!(long_bracket("=="), "[===[==]===]");
    }

    #[test]
    fn nul_is_refused_before_filling() {
        let p = params(vec![("Name", PropertyValue::String("a\0b".into()))]);
        let e = fill(&p).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest);
        let p = params(vec![("Na\0me", PropertyValue::Number(1.0))]);
        assert_eq!(fill(&p).unwrap_err().code, ErrorCode::InvalidRequest);
        let mut p = params(vec![("Name", PropertyValue::Number(1.0))]);
        p.path = "Workspace.\0".into();
        assert_eq!(fill(&p).unwrap_err().code, ErrorCode::InvalidRequest);
        let p = params(vec![(
            "Name",
            PropertyValue::String("x".repeat(MAX_STRING_BYTES + 1)),
        )]);
        assert_eq!(fill(&p).unwrap_err().code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn tagged_values_round_trip() {
        let values = [
            json!(true),
            json!(0.5),
            json!("Neon"),
            json!({ "type": "Vector3", "x": 1.0, "y": -2.5, "z": 3.0 }),
            json!({ "type": "Color3", "r": 1.0, "g": 0.5, "b": 0.0 }),
            json!({
                "type": "CFrame",
                "position": [0.0, 5.0, 0.0],
                "rotation": [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
            }),
        ];
        for v in values {
            let parsed: PropertyValue = serde_json::from_value(v.clone()).unwrap();
            assert!(same(&parsed.to_json(), &v), "{v}");
            assert!(parsed.matches(&v), "{v}");
        }
        // Unknown tags, extra fields and wrong arities are refused.
        for bad in [
            json!({ "type": "Vector2", "x": 1, "y": 2 }),
            json!({ "type": "Vector3", "x": 1, "y": 2, "z": 3, "w": 4 }),
            json!({ "type": "CFrame", "position": [0, 0], "rotation": [] }),
            json!(null),
            json!([1, 2, 3]),
        ] {
            assert!(
                serde_json::from_value::<PropertyValue>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn inspect_values_read_as_the_written_type() {
        // The shapes inspect_instance gave for the fixture Baseplate (0.6, Windows).
        let props: Map<String, Value> = serde_json::from_value(json!({
            "Transparency": 0,
            "Size": "2048, 16, 2048",
            "Color": "0.35686275362968445, 0.35686275362968445, 0.35686275362968445",
            "CFrame.Position": "0, -8, 0",
            "CFrame.Rotation": "1, 0, 0, 0, 1, 0, 0, 0, 1",
            "Material": "Enum.Material.Plastic",
        }))
        .unwrap();
        let v3 = PropertyValue::Typed(TypedValue::Vector3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });
        assert_eq!(
            v3.current_in("Size", &props),
            Some(json!({ "type": "Vector3", "x": 2048.0, "y": 16.0, "z": 2048.0 }))
        );
        let c3 = PropertyValue::Typed(TypedValue::Color3 {
            r: 0.0,
            g: 0.0,
            b: 0.0,
        });
        let color = c3.current_in("Color", &props).unwrap();
        assert!(same(
            &color,
            &json!({ "type": "Color3", "r": 0.356863, "g": 0.356863, "b": 0.356863 })
        ));
        let cf = PropertyValue::Typed(TypedValue::CFrame {
            position: [0.0; 3],
            rotation: [0.0; 9],
        });
        assert_eq!(
            cf.current_in("CFrame", &props).unwrap()["position"],
            json!([0.0, -8.0, 0.0])
        );
        assert_eq!(v3.current_in("Material", &props), None, "not a vector");
        assert_eq!(PropertyValue::Number(1.0).current_in("Nope", &props), None);
        // Another JSON type than the value's can't be compared.
        assert_eq!(PropertyValue::Number(1.0).current_in("Size", &props), None);
        assert_eq!(
            PropertyValue::String("x".into()).current_in("Transparency", &props),
            None
        );
        // Back to inspect's form, and read again as the same value.
        for (name, written) in [("Size", &v3), ("Color", &c3), ("CFrame", &cf)] {
            let live = written.current_in(name, &props).unwrap();
            let again: Map<String, Value> = inspect_form(name, &live).into_iter().collect();
            assert!(
                same(&written.current_in(name, &again).unwrap(), &live),
                "{name}"
            );
        }
        // An enum item matches its name.
        assert!(PropertyValue::String("Plastic".into()).matches(&json!("Enum.Material.Plastic")));
        assert!(!PropertyValue::String("Neon".into()).matches(&json!("Enum.Material.Plastic")));
    }

    #[test]
    fn numbers_compare_within_float32_precision() {
        // 0.2's history probe: 0.3 written, 0.30000001192092896 read back.
        assert!(near(0.3, 0.30000001192092896));
        assert!(same(&json!(0.3), &json!(0.30000001192092896)));
        assert!(same(&json!(0), &json!(0.0)));
        assert!(near(2048.0, 2048.0001));
        assert!(!near(0.5, 0.51));
        assert!(!near(0.0, 0.0001));
        assert!(!same(&json!(1), &json!("1")));
        assert!(!same(&json!([1, 2]), &json!([1, 2, 3])));
    }

    fn reply(v: Value) -> String {
        v.to_string()
    }

    #[test]
    fn a_well_formed_reply_parses() {
        let p = params(vec![
            ("A", PropertyValue::Number(1.0)),
            ("B", PropertyValue::Number(2.0)),
            ("C", PropertyValue::Number(3.0)),
        ]);
        let text = reply(json!({
            "template": SET_PROPERTIES_VERSION,
            "recording": "studio",
            "steps": [
                { "property": "A", "status": "applied", "readback": 1 },
                { "property": "B", "status": "failed", "error": "B is not a valid member of Part" },
                { "property": "C", "status": "not_reached" },
            ]
        }));
        let TemplateReply::Steps { steps, recording } = parse_reply(&text, &p).unwrap() else {
            panic!("steps");
        };
        assert_eq!(recording, Recording::Studio);
        assert_eq!(steps[0].status, StepStatus::Applied);
        assert_eq!(steps[0].readback, Some(json!(1)));
        assert_eq!(steps[1].status, StepStatus::Failed);
        assert_eq!(steps[2].status, StepStatus::NotReached);

        let conflict = reply(json!({
            "template": SET_PROPERTIES_VERSION,
            "conflict": [{ "property": "B", "live": 0.5 }]
        }));
        assert_eq!(
            parse_reply(&conflict, &p).unwrap(),
            TemplateReply::Conflict(vec![Conflict {
                property: "B".into(),
                live: json!(0.5)
            }])
        );
        let refused = reply(json!({
            "template": SET_PROPERTIES_VERSION,
            "refused": { "reason": "recording_unavailable" }
        }));
        assert!(matches!(
            parse_reply(&refused, &p).unwrap(),
            TemplateReply::Refused { reason, .. } if reason == "recording_unavailable"
        ));
    }

    #[test]
    fn both_recording_paths_parse() {
        // Studio's per-call recording held the write (what Studio's MCP server does, macOS run 1),
        // whatever landed; or the template's own, committed only when something landed.
        let p = params(vec![
            ("A", PropertyValue::Number(1.0)),
            ("B", PropertyValue::Number(2.0)),
        ]);
        let applied = json!([
            { "property": "A", "status": "applied", "readback": 1 },
            { "property": "B", "status": "applied", "readback": 2 },
        ]);
        let none = json!([
            { "property": "A", "status": "failed", "error": "x" },
            { "property": "B", "status": "not_reached" },
        ]);
        for (recording, steps, expected) in [
            ("studio", &applied, Recording::Studio),
            ("studio", &none, Recording::Studio),
            ("own_committed", &applied, Recording::OwnCommitted),
            ("own_cancelled", &none, Recording::OwnCancelled),
        ] {
            let text = reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": recording, "steps": steps
            }));
            let TemplateReply::Steps { recording: got, .. } = parse_reply(&text, &p).unwrap()
            else {
                panic!("steps");
            };
            assert_eq!(got, expected, "{text}");
        }
    }

    #[test]
    fn a_malformed_reply_is_internal_with_the_text() {
        let p = params(vec![
            ("A", PropertyValue::Number(1.0)),
            ("B", PropertyValue::Number(2.0)),
        ]);
        let ok_steps = json!([
            { "property": "A", "status": "applied" },
            { "property": "B", "status": "applied" },
        ]);
        let cases = [
            "not json".to_string(),
            reply(
                json!({ "template": "set_properties/0", "recording": "own_committed", "steps": ok_steps }),
            ),
            reply(
                json!({ "template": "set_properties/1", "recording": "committed", "steps": ok_steps }),
            ),
            reply(json!({ "recording": "own_committed", "steps": ok_steps })),
            reply(json!({ "template": SET_PROPERTIES_VERSION, "steps": ok_steps })),
            reply(json!({ "template": SET_PROPERTIES_VERSION, "recording": "own_committed" })),
            // An extra step.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_committed",
                "steps": [
                    { "property": "A", "status": "applied" },
                    { "property": "B", "status": "applied" },
                    { "property": "C", "status": "applied" },
                ]
            })),
            // Steps in another order.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_committed",
                "steps": [
                    { "property": "B", "status": "applied" },
                    { "property": "A", "status": "applied" },
                ]
            })),
            // Applied after a failure.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_committed",
                "steps": [
                    { "property": "A", "status": "failed", "error": "x" },
                    { "property": "B", "status": "applied" },
                ]
            })),
            // A failure with no error text.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_cancelled",
                "steps": [
                    { "property": "A", "status": "failed" },
                    { "property": "B", "status": "not_reached" },
                ]
            })),
            // Committed with nothing applied.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_committed",
                "steps": [
                    { "property": "A", "status": "failed", "error": "x" },
                    { "property": "B", "status": "not_reached" },
                ]
            })),
            // Cancelled with something applied.
            reply(json!({
                "template": SET_PROPERTIES_VERSION, "recording": "own_cancelled",
                "steps": ok_steps
            })),
            // The version 1 recording states.
            reply(
                json!({ "template": SET_PROPERTIES_VERSION, "recording": "committed", "steps": ok_steps }),
            ),
            reply(
                json!({ "template": SET_PROPERTIES_VERSION, "recording": "cancelled", "steps": ok_steps }),
            ),
            // An extra field.
            reply(
                json!({ "template": SET_PROPERTIES_VERSION, "recording": "own_committed", "steps": ok_steps, "extra": 1 }),
            ),
            reply(
                json!({ "template": SET_PROPERTIES_VERSION, "conflict": [{ "property": "Z", "live": 1 }] }),
            ),
            reply(json!({ "template": SET_PROPERTIES_VERSION, "conflict": [] })),
            reply(
                json!({ "template": SET_PROPERTIES_VERSION, "refused": { "reason": "because" } }),
            ),
        ];
        for text in cases {
            let e = parse_reply(&text, &p).unwrap_err();
            assert_eq!(e.code, ErrorCode::Internal, "{text}");
            assert_eq!(e.details.unwrap()["studio_text"], json!(text));
        }
    }

    /// The first thing in `luau` (outside whole-line comments) that may yield, compared without
    /// regard to case: `wait` (so `WaitForChild` too), `spawn`, `delay`, `defer`, `coroutine`,
    /// `task.`, `yield`, and any `…Async` method.
    fn may_yield(luau: &str) -> Option<&'static str> {
        let code = luau
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        [
            "wait",
            "spawn",
            "delay",
            "defer",
            "coroutine",
            "task.",
            "yield",
            "async",
        ]
        .into_iter()
        .find(|banned| code.contains(banned))
    }

    #[test]
    fn the_yield_check_catches_any_case_waitforchild_and_async() {
        for code in [
            "task.wait(1)",
            "TASK.WAIT(1)",
            "Wait(1)",
            "local p = workspace:WaitForChild(\"Part\")",
            "local id = Players:GetUserIdFromNameAsync(\"x\")",
            "HttpService:GetASYNC(url)",
            "task.defer(f)",
            "Delay(1, f)",
            "coroutine.wrap(f)()",
            "Spawn(f)",
            "coroutine.YIELD()",
        ] {
            assert!(may_yield(code).is_some(), "{code}");
        }
        assert_eq!(may_yield("-- task.wait() in a comment\nreturn 1"), None);
    }

    #[test]
    fn the_template_never_yields_and_carries_its_version() {
        assert_eq!(may_yield(SET_PROPERTIES_LUAU), None);
        let code: String = SET_PROPERTIES_LUAU
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(SET_PROPERTIES_LUAU.starts_with("-- betterstudio:set_properties v2"));
        assert!(code.contains(&["local TEMPLATE = \"", SET_PROPERTIES_VERSION, "\""].concat()));
        assert_eq!(SET_PROPERTIES_LUAU.matches(PLACEHOLDER).count(), 1);
        assert_eq!(TOLERANCE, 1e-6);
        assert!(code.contains("local TOLERANCE = 1e-6"));
        // The 0007 rule 10 steps, in order.
        let order = [
            "pcall(find, params.path)",
            "same(encode(live), step.baseline)",
            "IsRecordingInProgress()",
            "TryBeginRecording",
            "decode(step.value)",
            "s.readback = encode(live)",
            "FinishRecording",
            "answer({ steps = steps",
        ];
        let mut at = 0;
        for needle in order {
            let found = code[at..].find(needle).expect(needle);
            at += found;
        }
    }
}
