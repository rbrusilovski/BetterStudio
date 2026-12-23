//! Checks a tool's input against the schema the tool publishes, at every depth.
//!
//! serde alone lets some things through (a list where an object belongs, an unknown field in a
//! nested type that doesn't refuse them), and inside a choice between forms it can't say which
//! field is wrong. So the schema decides first, and serde only turns what fits into the type.
//!
//! [`checkable`] refuses, when the daemon starts, a schema with anything in it that [`check`]
//! wouldn't look at, so what a tool publishes is what is checked.

use betterstudio_protocol::OperationError;
use betterstudio_protocol::text::one_line;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::refuse_field;

/// Reads `input` as a `T`, whose schema is `schema`, or says which field doesn't fit and why.
pub(crate) fn parse<T: DeserializeOwned>(
    schema: &Value,
    input: Value,
) -> Result<T, OperationError> {
    check(schema, &input)?;
    serde_path_to_error::deserialize(input).map_err(|err| {
        // Only what a schema can't say, such as a type's own rule for a text. serde's words may
        // quote the value, which is what the agent itself just sent.
        let words = one_line(&err.inner().to_string());
        let words: String = words.chars().take(200).collect();
        refuse_field(
            &err.path().to_string(),
            "bad_value",
            &format!(" can't be used: {words}"),
        )
    })
}

/// Refuses an input that doesn't fit `schema`, naming the first field that doesn't.
pub(super) fn check(schema: &Value, input: &Value) -> Result<(), OperationError> {
    misfit(schema, schema, input, "").map_or(Ok(()), |m| {
        let field = if m.field.is_empty() {
            "input"
        } else {
            &m.field
        };
        Err(refuse_field(field, m.reason, &m.problem))
    })
}

struct Misfit {
    field: String,
    reason: &'static str,
    /// Completes the sentence that starts with the field. Never quotes the input.
    problem: String,
}

fn bad(field: &str, reason: &'static str, problem: impl Into<String>) -> Option<Misfit> {
    Some(Misfit {
        field: field.to_string(),
        reason,
        problem: problem.into(),
    })
}

/// The path of `name` inside `at`, written as `camera.position` or `points[2].x`.
fn inside(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_string()
    } else {
        format!("{at}.{name}")
    }
}

fn resolve<'s>(root: &'s Value, mut schema: &'s Value) -> &'s Value {
    while let Some(to) = schema.get("$ref").and_then(Value::as_str) {
        schema = to
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
            .expect("checkable() follows every $ref");
    }
    schema
}

fn misfit(root: &Value, schema: &Value, value: &Value, at: &str) -> Option<Misfit> {
    let Some(rules) = resolve(root, schema).as_object() else {
        return None; // `true`: anything fits.
    };
    if let Some(only) = rules.get("const")
        && value != only
    {
        return bad(at, "bad_value", format!(" must be {only}"));
    }
    if let Some(Value::Array(allowed)) = rules.get("enum")
        && !allowed.contains(value)
    {
        return bad(
            at,
            "bad_value",
            format!(" must be one of {}", listed(allowed)),
        );
    }
    if let Some(kinds) = rules.get("type") {
        let kinds = types(kinds);
        if !kinds.iter().any(|kind| is_a(value, kind)) {
            let wanted: Vec<&str> = kinds.iter().map(|kind| said(kind)).collect();
            let problem = format!(
                " must be {}, not {}",
                wanted.join(" or "),
                said(type_of(value))
            );
            return bad(at, "wrong_type", problem);
        }
    }
    if let Some(problem) = out_of_format(rules, value) {
        return bad(at, "bad_value", problem);
    }
    let found = match value {
        Value::Object(fields) => in_object(root, rules, fields, at),
        Value::Array(items) => in_array(root, rules, items, at),
        Value::Number(number) => in_number(rules, number.as_f64()?, at),
        _ => None,
    };
    found.or_else(|| {
        ["oneOf", "anyOf"]
            .iter()
            .filter_map(|name| rules.get(*name)?.as_array())
            .find_map(|forms| in_choice(root, forms, value, at))
    })
}

fn in_object(
    root: &Value,
    rules: &Map<String, Value>,
    fields: &Map<String, Value>,
    at: &str,
) -> Option<Misfit> {
    let none = Map::new();
    let known = rules
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    let others = rules.get("additionalProperties");
    // An unknown field comes first: it is often the misspelling of a missing one.
    for (name, value) in fields {
        let found = match (known.get(name), others) {
            (Some(schema), _) => misfit(root, schema, value, &inside(at, name)),
            (None, Some(Value::Bool(false))) => {
                let names: Vec<&str> = known.keys().map(String::as_str).collect();
                let problem = format!(" isn't a known field; known here: {}", names.join(", "));
                bad(&inside(at, name), "unknown_field", problem)
            }
            (None, Some(schema)) => misfit(root, schema, value, &inside(at, name)),
            (None, None) => None,
        };
        if found.is_some() {
            return found;
        }
    }
    let required = rules.get("required").and_then(Value::as_array)?;
    let mut required = required.iter().filter_map(Value::as_str);
    let missing = required.find(|name| !fields.contains_key(*name))?;
    bad(&inside(at, missing), "missing", " is missing")
}

fn in_array(root: &Value, rules: &Map<String, Value>, items: &[Value], at: &str) -> Option<Misfit> {
    let count = items.len() as u64;
    let bound = |name| rules.get(name).and_then(Value::as_u64);
    if let Some(least) = bound("minItems").filter(|least| count < *least) {
        return bad(
            at,
            "bad_value",
            format!(" must have at least {least} items"),
        );
    }
    if let Some(most) = bound("maxItems").filter(|most| count > *most) {
        return bad(at, "bad_value", format!(" must have at most {most} items"));
    }
    let first = rules.get("prefixItems").and_then(Value::as_array);
    let first = first.map(Vec::as_slice).unwrap_or_default();
    items.iter().enumerate().find_map(|(n, item)| {
        let schema = first.get(n).or_else(|| rules.get("items"))?;
        misfit(root, schema, item, &format!("{at}[{n}]"))
    })
}

/// The bounds a whole number's type has but its schema only names.
fn out_of_format(rules: &Map<String, Value>, value: &Value) -> Option<String> {
    let number = value.as_i64().map(i128::from);
    let number = number.or_else(|| value.as_u64().map(i128::from))?;
    let (least, most) = match rules.get("format")?.as_str()? {
        "int32" => (i32::MIN.into(), i32::MAX.into()),
        "uint32" => (0, u32::MAX.into()),
        "int" | "int64" => (i64::MIN.into(), i64::MAX.into()),
        _ => return None,
    };
    let fits = (least..=most).contains(&number);
    (!fits).then(|| format!(" must be {least} to {most}"))
}

fn in_number(rules: &Map<String, Value>, number: f64, at: &str) -> Option<Misfit> {
    let bound = |name| rules.get(name).and_then(Value::as_f64);
    if let Some(least) = bound("minimum").filter(|least| number < *least) {
        return bad(at, "bad_value", format!(" must be at least {least}"));
    }
    if let Some(most) = bound("maximum").filter(|most| number > *most) {
        return bad(at, "bad_value", format!(" must be at most {most}"));
    }
    None
}

/// Whether `value` has one of the `forms`. When it has none but means to have a certain one, what is
/// wrong with it there is named.
fn in_choice(root: &Value, forms: &[Value], value: &Value, at: &str) -> Option<Misfit> {
    let mut problems = Vec::new();
    for form in forms {
        // `?`: it fits this one, so nothing is wrong.
        problems.push(misfit(root, form, value, at)?);
    }
    let forms: Vec<&Value> = forms.iter().map(|form| resolve(root, form)).collect();
    if let Some(meant) = meant(&forms, value) {
        return Some(problems.swap_remove(meant));
    }
    // `null` is the form of an `Option` that nobody means by giving something else.
    let (forms, mut problems): (Vec<&Value>, Vec<Misfit>) = forms
        .into_iter()
        .zip(problems)
        .filter(|(form, _)| form.get("type") != Some(&Value::from("null")))
        .unzip();
    let wrong_type = |p: &Misfit| p.reason == "wrong_type" && p.field == at;
    let same = |two: &[Misfit]| two[0].problem == two[1].problem;
    if problems.len() == 1 || problems.iter().all(wrong_type) && problems.windows(2).all(same) {
        return problems.pop();
    }
    // With a tag (serde's `kind`), it is the tag that is missing or wrong.
    if value.is_object()
        && let Some((name, _)) = forms.iter().find_map(|form| tag(form))
    {
        let tags = forms.iter().filter_map(|form| tag(form));
        let one_of: Vec<String> = tags.map(|(_, only)| only.to_string()).collect();
        let one_of = one_of.join(", ");
        let field = inside(at, name);
        return match value.get(name) {
            None => bad(
                &field,
                "missing",
                format!(" is missing; it is one of {one_of}"),
            ),
            Some(_) => bad(&field, "bad_value", format!(" must be one of {one_of}")),
        };
    }
    let labels: Vec<String> = forms.iter().map(|form| label(root, form)).collect();
    let problem = format!(" must be one of {}", labels.join(", "));
    bad(at, "bad_value", problem)
}

/// Which of the `forms` an object means to have: the one whose tag it has, or else, of those without
/// a tag, the one that knows most of its fields. Serde's default way to write a choice, an object
/// with the form's name as its only field, is the simplest case of that.
fn meant(forms: &[&Value], value: &Value) -> Option<usize> {
    let given = value.as_object()?;
    let has_tag =
        |form: &&Value| tag(form).is_some_and(|(name, only)| given.get(name) == Some(only));
    if let Some(tagged) = forms.iter().position(has_tag) {
        return Some(tagged);
    }
    let known = |form: &&Value| {
        let fields = form.get("properties").and_then(Value::as_object);
        let fields = fields.filter(|_| tag(form).is_none());
        fields.map_or(0, |f| {
            given.keys().filter(|name| f.contains_key(*name)).count()
        })
    };
    let known: Vec<usize> = forms.iter().map(known).collect();
    let most = *known.iter().max().filter(|most| **most > 0)?;
    known.iter().position(|count| *count == most)
}

/// The field of `form` that always has the same value, and that value.
fn tag(form: &Value) -> Option<(&str, &Value)> {
    let mut fields = form.get("properties")?.as_object()?.iter();
    fields.find_map(|(name, rule)| Some((name.as_str(), rule.get("const")?)))
}

/// The name of the only field `form` has, if it must be there.
fn only_field(form: &Value) -> Option<&str> {
    let fields = form.get("properties")?.as_object()?;
    let required = form.get("required")?.as_array()?;
    (fields.len() == 1 && required.len() == 1).then(|| required[0].as_str())?
}

/// A form in a list of the allowed ones: the texts it can be, `{"name": …}`, what kind of value, or
/// the forms it is itself a choice between.
fn label(root: &Value, form: &Value) -> String {
    for choice in ["oneOf", "anyOf"] {
        if let Some(Value::Array(forms)) = form.get(choice) {
            let labels = forms.iter().map(|form| label(root, resolve(root, form)));
            return labels.collect::<Vec<_>>().join(", ");
        }
    }
    if let Some(only) = form.get("const") {
        return only.to_string();
    }
    if let Some(Value::Array(allowed)) = form.get("enum") {
        return listed(allowed);
    }
    if let Some(name) = only_field(form) {
        return format!("{{{name:?}: …}}");
    }
    let kinds = form.get("type").map(types).unwrap_or_default();
    let kinds: Vec<&str> = kinds.into_iter().map(said).collect();
    kinds.join(" or ")
}

fn listed(values: &[Value]) -> String {
    let texts: Vec<String> = values.iter().map(Value::to_string).collect();
    texts.join(", ")
}

fn types(kinds: &Value) -> Vec<&str> {
    match kinds {
        Value::String(kind) => vec![kind],
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn is_a(value: &Value, kind: &str) -> bool {
    match kind {
        "integer" => value.is_i64() || value.is_u64(),
        kind => type_of(value) == kind,
    }
}

fn said(kind: &str) -> &str {
    match kind {
        "null" => "null",
        "boolean" => "true or false",
        "integer" => "a whole number",
        "number" => "a number",
        "string" => "a text",
        "array" => "a list",
        "object" => "an object",
        other => other,
    }
}

/// Says what in a tool's input schema [`check`] wouldn't look at, if anything: a rule it doesn't
/// know, an object that doesn't say whether it takes unknown fields, or a type that contains
/// itself, for which a small input could take very long to check.
pub(super) fn checkable(root: &Value) -> Result<(), String> {
    known(root, root, &mut Vec::new())
}

/// `within` holds the types `schema` is part of.
fn known<'s>(root: &'s Value, schema: &'s Value, within: &mut Vec<&'s str>) -> Result<(), String> {
    let Some(rules) = schema.as_object() else {
        return Ok(());
    };
    let object = rules.contains_key("properties")
        || rules
            .get("type")
            .is_some_and(|kinds| types(kinds).contains(&"object"));
    if object && !rules.contains_key("additionalProperties") {
        let fields = rules.get("properties").and_then(Value::as_object);
        let names: Vec<&String> = fields.into_iter().flatten().map(|f| f.0).collect();
        return Err(format!(
            "the type with the fields {names:?} needs #[serde(deny_unknown_fields)]"
        ));
    }
    const SAID_ONLY: [&str; 8] = [
        "$schema",
        "$defs",
        "title",
        "description",
        "default",
        "examples",
        "format",
        "deprecated",
    ];
    let checked: Vec<(&String, &Value)> = rules
        .iter()
        .filter(|(rule, _)| !SAID_ONLY.contains(&rule.as_str()))
        .collect();
    for (rule, value) in &checked {
        match rule.as_str() {
            "$ref" => {
                // `resolve` drops what stands beside it.
                if checked.len() > 1 {
                    return Err(format!("{value} has other rules beside it"));
                }
                let name = value.as_str().unwrap_or_default();
                let found = name.strip_prefix('#').and_then(|to| root.pointer(to));
                let Some(found) = found else {
                    return Err(format!("{value} isn't in the schema"));
                };
                if within.contains(&name) {
                    return Err(format!("the type {value} contains itself"));
                }
                within.push(name);
                known(root, found, within)?;
                within.pop();
            }
            "properties" => {
                for (_, field) in value.as_object().into_iter().flatten() {
                    known(root, field, within)?;
                }
            }
            "oneOf" | "anyOf" | "prefixItems" => {
                for form in value.as_array().into_iter().flatten() {
                    known(root, form, within)?;
                }
            }
            "items" | "additionalProperties" => known(root, value, within)?,
            "type" | "required" | "const" | "enum" | "minimum" | "maximum" | "minItems"
            | "maxItems" => {}
            other => return Err(format!("the rule `{other}` isn't one BetterStudio checks")),
        }
    }
    Ok(())
}
