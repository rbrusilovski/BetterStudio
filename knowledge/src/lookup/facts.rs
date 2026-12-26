//! What the reference says about one name, field by field. A field it doesn't give is left out or
//! named in [`Match::not_given`], never filled in.

use rusqlite::params;
use serde_json::{Map, Value};

use super::names::{At, Hit, Names};
use super::{Deprecated, Match, Member, Parameter, Returned, RobloxSays, Security, Split, cost};
use crate::error::Result;
use crate::store::{Snapshot, damaged, unreadable};

/// Everything about one hit: what is always shown, and the long parts, which may not fit.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub shown: Match,
    pub record: String,
    /// Roblox's longer text.
    pub text: String,
    pub members: Vec<Member>,
    /// The classes that inherit from this one.
    pub children: Vec<String>,
    pub stated: Stated,
}

/// The facts of one entry that an answer rests on, each by its name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stated {
    /// Every value of each. A blank one is given, but doesn't say anything.
    facts: Vec<(&'static str, Vec<String>)>,
    tags: Vec<String>,
    /// Whether a message says that it is deprecated. It can say so without the tag.
    message: bool,
}

const SECURITY: &str = "security";
const CAPABILITIES: &str = "capabilities";
/// How the reference writes that something needs no security.
const NO_SECURITY: &str = "None";
const DEPRECATED: &str = "Deprecated";

impl Stated {
    fn is_deprecated(&self) -> bool {
        self.message || self.tags.iter().any(|tag| tag == DEPRECATED)
    }

    /// How `new` says less than this, or warns of more. A fact that says something else isn't worse.
    pub fn worse_in(&self, new: &Self) -> Vec<String> {
        let blank = |values: &[String]| values.iter().filter(|v| v.trim().is_empty()).count();
        let (mut gone, mut says) = (Vec::new(), Vec::new());
        for ((name, old), (_, new)) in self.facts.iter().zip(&new.facts) {
            // A parameter less is another signature. None at all means that nothing says them.
            if (new.is_empty() && !old.is_empty()) || blank(new) > blank(old) {
                gone.push(*name);
                continue;
            }
            let both = || old.iter().zip(new);
            let opened = both().any(|(old, new)| old != NO_SECURITY && new == NO_SECURITY);
            let closed = both().any(|(old, new)| {
                old == NO_SECURITY && new != NO_SECURITY && !new.trim().is_empty()
            });
            match *name {
                SECURITY if opened => says.push("is open to more scripts there".to_string()),
                CAPABILITIES if opened => says.push("needs no capability there any more".into()),
                _ => {}
            }
            if *name == SECURITY && closed {
                says.push("isn't open to every script there".into());
            }
        }
        if !gone.is_empty() {
            says.insert(0, format!("no longer says its {}", gone.join(", ")));
        }
        match (self.is_deprecated(), new.is_deprecated()) {
            (true, false) => says.push("isn't deprecated there any more".into()),
            (false, true) => says.push("is deprecated there".into()),
            _ => {}
        }
        // The tag that says so is in the line above, unless a message still does.
        let is_said = |tag: &str| tag == DEPRECATED && !new.message;
        let mut lost = self.tags.iter().filter(|tag| !new.tags.contains(tag));
        if lost.any(|tag| !is_said(tag)) {
            says.push("no longer has all its tags".into());
        }
        says
    }

    /// Whether `new` says it is deprecated and this doesn't, when only one of the two has the engine
    /// data. Tags are part of that, so only a message in `new` counts.
    pub fn newly_deprecated_in(&self, new: &Self) -> bool {
        new.message && !self.is_deprecated()
    }
}

impl Facts {
    /// Moves the texts beside the facts to the long text, which can be read in parts, from the one
    /// that would make them cost more than `most`.
    pub fn shorten(&mut self, most: usize) {
        let mut left = most;
        let mut moved = String::new();
        let mut keep = |what: Option<&str>, says: &mut Option<String>| {
            let Some(text) = says else { return };
            let costs = cost(text);
            if costs <= left {
                left -= costs;
                return;
            }
            left = 0;
            if let Some(what) = what {
                moved.push_str(&format!("{what}: "));
            }
            moved.push_str(text);
            moved.push_str("\n\n");
            *says = None;
        };
        let shown = &mut self.shown;
        keep(None, &mut shown.roblox_says.summary);
        if let Some(deprecated) = &mut shown.deprecated {
            keep(Some("deprecation_message"), &mut deprecated.roblox_says);
        }
        for parameter in &mut shown.parameters {
            let name = parameter.name.clone();
            keep(name.as_deref(), &mut parameter.roblox_says);
        }
        for returned in &mut shown.returns {
            keep(Some("returns"), &mut returned.roblox_says);
        }
        shown.parameters.retain(Parameter::says_something);
        shown.returns.retain(Returned::says_something);
        self.text.insert_str(0, &moved);
    }
}

/// One row of the snapshot.
struct Row {
    summary: String,
    description: String,
    deprecation: String,
    parameter_text: Vec<Option<String>>,
    return_text: Vec<Option<String>>,
    fields: Map<String, Value>,
}

fn row(snapshot: &Snapshot, id: &str) -> Result<Row> {
    let lists = |text: String| {
        serde_json::from_str(&text).map_err(|_| damaged("a list of texts can't be read"))
    };
    let (summary, description, deprecation, parameters, returns) = snapshot
        .db()
        .query_row(
            "SELECT coalesce(summary, ''), coalesce(description, ''),
             coalesce(deprecation_message, ''), parameter_text, return_text
             FROM symbol WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(unreadable)?;
    let mut read = snapshot
        .db()
        .prepare("SELECT field, value FROM engine_data WHERE symbol = ?1")
        .map_err(unreadable)?;
    let mut rows = read.query([id]).map_err(unreadable)?;
    let mut fields = Map::new();
    while let Some(row) = rows.next().map_err(unreadable)? {
        let value: String = row.get(1).map_err(unreadable)?;
        let value = serde_json::from_str(&value).map_err(|_| damaged("a field can't be read"))?;
        fields.insert(row.get(0).map_err(unreadable)?, value);
    }
    Ok(Row {
        summary,
        description,
        deprecation,
        parameter_text: lists(parameters)?,
        return_text: lists(returns)?,
        fields,
    })
}

fn some(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Takes a field out when it is a text; anything else stays, to be shown as it is.
fn take_text(fields: &mut Map<String, Value>, name: &str) -> Option<String> {
    match fields.get(name) {
        Some(Value::String(_)) => match fields.remove(name) {
            Some(Value::String(text)) => Some(text),
            _ => None,
        },
        _ => None,
    }
}

/// Takes a field out when it is a list of texts. No list at all is an empty one.
fn take_texts(fields: &mut Map<String, Value>, name: &str) -> Option<Vec<String>> {
    let list = match fields.get(name)? {
        Value::Null => Vec::new(),
        Value::Array(list) => list
            .iter()
            .map(|one| one.as_str().map(str::to_string))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    fields.remove(name);
    Some(list)
}

/// Takes out a list of parameters or returned values, if each is a map of texts with only `known`
/// fields.
fn take_maps(
    fields: &mut Map<String, Value>,
    name: &str,
    known: &[&str],
) -> Option<Vec<Map<String, Value>>> {
    let list = match fields.get(name)? {
        Value::Null => Vec::new(),
        Value::Array(list) => {
            let fits = |map: &Map<String, Value>| {
                map.iter().all(|(key, value)| {
                    known.contains(&key.as_str()) && (value.is_string() || value.is_null())
                })
            };
            list.iter()
                .map(|one| one.as_object().filter(|map| fits(map)).cloned())
                .collect::<Option<_>>()?
        }
        _ => return None,
    };
    fields.remove(name);
    Some(list)
}

fn take_security(fields: &mut Map<String, Value>) -> Option<Security> {
    let security = match fields.get("security")? {
        Value::String(both) => Security::Both(both.clone()),
        Value::Object(map) if map.len() == 2 => Security::Split(Split {
            read: map.get("read")?.as_str()?.to_string(),
            write: map.get("write")?.as_str()?.to_string(),
        }),
        _ => return None,
    };
    fields.remove("security");
    Some(security)
}

fn text_of(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)?.as_str().map(str::to_string)
}

/// Whether the reference marks a type deprecated, with the tag or with a message.
pub(super) fn deprecated(snapshot: &Snapshot, id: &str) -> Result<bool> {
    let row = row(snapshot, id)?;
    let tagged = row.fields.get("tags").and_then(Value::as_array);
    let tagged = tagged.is_some_and(|tags| tags.iter().any(|tag| tag == "Deprecated"));
    Ok(tagged || some(&row.deprecation).is_some())
}

/// The file in the reference a record is, such as `classes/Widget.yaml`.
pub(super) fn file(record: &str) -> &str {
    let at = record.find(crate::sources::ENGINE_FOLDER);
    at.map_or(record, |at| {
        &record[at + crate::sources::ENGINE_FOLDER.len()..]
    })
}

/// Everything about `hit`.
pub(super) fn read(snapshot: &Snapshot, names: &Names, hit: &Hit) -> Result<Facts> {
    let name = names.get(hit.at);
    let mut row = row(snapshot, &name.id)?;
    let fields = &mut row.fields;
    let has_data = snapshot.manifest().engine_data;
    // Only the names of samples kept somewhere else.
    fields.remove("code_samples");

    let parameters = take_maps(fields, "parameters", &["name", "type", "default"]);
    let parameters: Vec<Parameter> = match &parameters {
        Some(list) => {
            let texts = row.parameter_text.iter().chain(std::iter::repeat(&None));
            list.iter()
                .zip(texts)
                .map(|(one, text)| Parameter {
                    name: text_of(one, "name"),
                    of_type: text_of(one, "type"),
                    default: text_of(one, "default"),
                    roblox_says: text.as_deref().and_then(some),
                })
                .collect()
        }
        // The names and types were removed, or are shown as they are in `other`.
        None => (row.parameter_text.iter())
            .map(|text| Parameter {
                name: None,
                of_type: None,
                default: None,
                roblox_says: text.as_deref().and_then(some),
            })
            .collect(),
    };
    let returns = take_maps(fields, "returns", &["type"]);
    let known_returns = returns.is_some();
    let returns: Vec<Returned> = match returns {
        Some(list) => {
            let texts = row.return_text.iter().chain(std::iter::repeat(&None));
            list.iter()
                .zip(texts)
                .map(|(one, text)| Returned {
                    of_type: text_of(one, "type"),
                    roblox_says: text.as_deref().and_then(some),
                })
                .collect()
        }
        None => (row.return_text.iter())
            .map(|text| Returned {
                of_type: None,
                roblox_says: text.as_deref().and_then(some),
            })
            .collect(),
    };
    let of_type = take_text(fields, "type");
    let value = take_text(fields, "value");
    let operator = ["type_a", "operation", "type_b", "return_type"].map(|f| take_text(fields, f));
    let security = take_security(fields);
    let capabilities = take_texts(fields, "capabilities");
    let thread_safety = take_text(fields, "thread_safety");
    let tags = take_texts(fields, "tags");
    let inherits_known = take_texts(fields, "inherits").is_some();
    let children = take_texts(fields, "descendants").unwrap_or_default();

    let ask = names.ask(hit.at);
    let own = name.owner == hit.at;
    let signature = match name.kind.as_str() {
        _ if !has_data || own => None,
        "enum_item" => value.as_ref().map(|value| format!("{ask} = {value}")),
        "math_operation" => match &operator {
            [Some(a), Some(sign), Some(b), Some(result)] => {
                Some(format!("{a} {sign} {b}: {result}"))
            }
            _ => None,
        },
        "property" | "constant" => of_type
            .as_ref()
            .map(|t| format!("{}: {t}", name.name.trim())),
        _ => Some(call(name.name.trim(), &parameters, &returns)),
    };
    let not_given = if !has_data || own || ["enum_item", "math_operation"].contains(&&*name.kind) {
        Vec::new()
    } else {
        let callable = ["method", "function", "callback", "constructor"].contains(&&*name.kind);
        [
            (callable && !known_returns, "returns"),
            (security.is_none(), "security"),
            (capabilities.is_none(), "capabilities"),
            (thread_safety.is_none(), "thread_safety"),
        ]
        .into_iter()
        .filter(|(missing, _)| *missing)
        .map(|(_, field)| field.to_string())
        .collect()
    };
    let tagged = tags
        .as_ref()
        .map(|tags| tags.iter().any(|tag| tag == "Deprecated"));
    let message = some(&row.deprecation);
    // The class asked about first, then the one the member is on.
    let mut deprecated_types = Vec::new();
    if !own {
        for at in hit.inherited_by.into_iter().chain([name.owner]) {
            if deprecated(snapshot, &names.get(at).id)? {
                deprecated_types.push(names.get(at).name.clone());
            }
        }
    }
    let inherits: Vec<String> = names
        .ancestors(hit.at)
        .iter()
        .map(|at| names.get(*at).name.clone())
        .collect();

    let types = |of: &mut dyn Iterator<Item = &Option<String>>| -> Vec<String> {
        of.map(|of_type| of_type.clone().unwrap_or_default())
            .collect()
    };
    let stated = Stated {
        facts: vec![
            ("type", of_type.iter().cloned().collect()),
            ("value", value.iter().cloned().collect()),
            (
                "parameters' types",
                types(&mut parameters.iter().map(|p| &p.of_type)),
            ),
            (
                "returned types",
                types(&mut returns.iter().map(|r| &r.of_type)),
            ),
            ("superclasses", inherits.clone()),
            (
                SECURITY,
                match &security {
                    Some(Security::Both(both)) => vec![both.clone(); 2],
                    Some(Security::Split(split)) => vec![split.read.clone(), split.write.clone()],
                    None => Vec::new(),
                },
            ),
            (
                CAPABILITIES,
                match &capabilities {
                    // It says that none is needed.
                    Some(list) if list.is_empty() => vec![NO_SECURITY.into()],
                    list => list.clone().unwrap_or_default(),
                },
            ),
            ("thread safety", thread_safety.iter().cloned().collect()),
        ],
        tags: tags.clone().unwrap_or_default(),
        message: message.is_some(),
    };

    // Whatever is left, also what a later reference adds.
    fields.retain(|_, value| match value {
        Value::Null => false,
        Value::Array(list) => !list.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    });
    let shown = Match {
        name: ask,
        kind: name.kind.clone(),
        source: file(&name.record).into(),
        inherited_by: hit.inherited_by.map(|at| names.get(at).name.clone()),
        hides: hit.hides.iter().map(|at| names.label(*at)).collect(),
        signature,
        security,
        capabilities,
        thread_safety,
        not_given,
        deprecated: (tagged == Some(true) || message.is_some()).then_some(Deprecated {
            tagged,
            roblox_says: message,
        }),
        deprecated_types,
        tags: tags.unwrap_or_default(),
        inherits: inherits_known
            .then_some(inherits)
            .filter(|_| name.kind == "class"),
        parameters: parameters
            .into_iter()
            .filter(Parameter::says_something)
            .collect(),
        returns: returns
            .into_iter()
            .filter(Returned::says_something)
            .collect(),
        other: fields.clone(),
        roblox_says: RobloxSays {
            summary: some(&row.summary),
            text: None,
        },
        members: Vec::new(),
        children: Vec::new(),
    };
    Ok(Facts {
        shown,
        record: name.record.clone(),
        text: some(&row.description).unwrap_or_default(),
        members: members(snapshot, names, hit.at)?,
        children,
        stated,
    })
}

/// `Name(a: Type, b: Type = default): Returned`.
fn call(name: &str, parameters: &[Parameter], returns: &[Returned]) -> String {
    let parameters: Vec<String> = parameters
        .iter()
        .map(|p| {
            let mut text = p.name.clone().unwrap_or_else(|| "?".into());
            if let Some(of_type) = &p.of_type {
                text = format!("{text}: {of_type}");
            }
            match p.default.as_deref() {
                None | Some("") => text,
                Some(default) => format!("{text} = {default}"),
            }
        })
        .collect();
    let returned: Vec<&str> = returns
        .iter()
        .map(|r| r.of_type.as_deref().unwrap_or("?"))
        .collect();
    let returned = match returned.as_slice() {
        [] => String::new(),
        [one] => format!(": {one}"),
        many => format!(": ({})", many.join(", ")),
    };
    format!("{name}({}){returned}", parameters.join(", "))
}

/// A type's own members. An enum's items come with their values.
fn members(snapshot: &Snapshot, names: &Names, owner: At) -> Result<Vec<Member>> {
    let own = names.members(owner);
    let mut read = snapshot
        .db()
        .prepare("SELECT value FROM engine_data WHERE symbol = ?1 AND field = 'value'")
        .map_err(unreadable)?;
    let mut found = Vec::new();
    for at in own {
        let name = names.get(*at);
        let shown = match name.kind.as_str() {
            "enum_item" => {
                let value: Option<String> = read
                    .query_map([&name.id], |row| row.get::<_, String>(0))
                    .and_then(|mut rows| rows.next().transpose())
                    .map_err(unreadable)?;
                match value.and_then(|json| serde_json::from_str::<String>(&json).ok()) {
                    Some(value) => format!("{} = {value}", name.name),
                    None => name.name.clone(),
                }
            }
            "math_operation" => names.ask(*at),
            _ => names.short(*at).to_string(),
        };
        found.push(Member {
            kind: name.kind.clone(),
            name: shown,
        });
    }
    Ok(found)
}
