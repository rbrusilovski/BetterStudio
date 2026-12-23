//! `skill.toml`, `licenses.json` and the lock file as one kind of tree, and taking it apart field
//! by field. Written by hand rather than derived, because a derived error repeats what the file
//! says.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use toml::de::{DeTable, DeValue};

use crate::FORMAT_VERSION;
use crate::finding::{Finding, Findings, Reason, Refused};
use crate::text::{describe, is_refused, line_at};

/// The most entries a list may have.
const MOST_ENTRIES: usize = 100;

#[derive(Debug)]
pub(crate) enum Node {
    Text(String),
    Whole(i64),
    Bool(bool),
    List(Vec<Node>),
    Table(Vec<(String, Node)>),
    /// Anything the format has no use for: a date, a number with a point, JSON's `null`.
    Other,
}

/// A file taken apart: its top table, and the line of each field where it is known.
pub(crate) struct Document {
    file: &'static str,
    root: Node,
    lines: BTreeMap<String, usize>,
}

impl Document {
    pub fn from_toml(file: &'static str, text: &str) -> Result<Self, Refused> {
        let table = DeTable::parse(text).map_err(|err| {
            // Its own words aren't repeated: they could quote the file.
            let line = err.span().map(|span| line_at(text, span.start));
            broken(file, line, "isn't valid TOML, or gives a field twice")
        })?;
        let mut lines = BTreeMap::new();
        let root = from_toml_table(table.get_ref(), "", text, &mut lines);
        Ok(Self { file, root, lines })
    }

    pub fn from_json(file: &'static str, text: &str) -> Result<Self, Refused> {
        let root = serde_json::from_str(text).map_err(|err| {
            let message = if err.is_data() {
                "gives the same name twice"
            } else {
                "isn't valid JSON"
            };
            broken(file, Some(err.line()), message)
        })?;
        let lines = BTreeMap::new();
        Ok(Self { file, root, lines })
    }

    /// The top table, once its `format_version` is one we read. That is looked at first, so a
    /// newer file is called newer and not broken.
    pub fn open(self, found: &mut Findings) -> Result<(Reader, Table), Refused> {
        let reader = Reader {
            file: self.file,
            lines: self.lines,
        };
        let Node::Table(entries) = self.root else {
            return Err(broken(self.file, None, "must be a table of fields"));
        };
        let mut top = Table {
            field: String::new(),
            entries,
        };
        if let Some(item) = top.take(&reader, "format_version", found) {
            match item.node {
                Node::Whole(FORMAT_VERSION) => {}
                Node::Whole(newer) if newer > FORMAT_VERSION => {
                    let message = "is newer than this BetterStudio reads: update BetterStudio";
                    let finding = reader.finding(&item.field, message.into());
                    return Err(Refused::one(Reason::NewerFormat, finding));
                }
                _ => reader.refuse(&item.field, "must be 1", found),
            }
        }
        Ok((reader, top))
    }
}

fn broken(file: &str, line: Option<usize>, message: &str) -> Refused {
    let finding = Finding {
        file: Some(file.into()),
        line,
        field: None,
        message: message.into(),
    };
    Refused::one(Reason::Broken, finding)
}

fn from_toml_table(
    table: &DeTable<'_>,
    field: &str,
    text: &str,
    lines: &mut BTreeMap<String, usize>,
) -> Node {
    let mut entries = Vec::new();
    for (key, value) in table {
        let field = join(field, key.get_ref());
        lines.insert(field.clone(), line_at(text, key.span().start));
        let node = from_toml_value(value.get_ref(), &field, text, lines);
        entries.push((key.get_ref().to_string(), node));
    }
    Node::Table(entries)
}

fn from_toml_value(
    value: &DeValue<'_>,
    field: &str,
    text: &str,
    lines: &mut BTreeMap<String, usize>,
) -> Node {
    match value {
        DeValue::String(value) => Node::Text(value.to_string()),
        DeValue::Integer(value) => {
            i64::from_str_radix(value.as_str(), value.radix()).map_or(Node::Other, Node::Whole)
        }
        DeValue::Boolean(value) => Node::Bool(*value),
        DeValue::Array(values) => {
            let mut nodes = Vec::new();
            for (at, value) in values.iter().enumerate() {
                let field = format!("{field}[{at}]");
                lines.insert(field.clone(), line_at(text, value.span().start));
                nodes.push(from_toml_value(value.get_ref(), &field, text, lines));
            }
            Node::List(nodes)
        }
        DeValue::Table(table) => from_toml_table(table, field, text, lines),
        DeValue::Float(_) | DeValue::Datetime(_) => Node::Other,
    }
}

fn join(field: &str, name: &str) -> String {
    if field.is_empty() {
        name.into()
    } else {
        format!("{field}.{name}")
    }
}

/// JSON as it is, except that a name given twice is an error: a reader that keeps the first and one
/// that keeps the last would see two different files.
impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Node;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Node, E> {
                Ok(Node::Bool(value))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Node, E> {
                Ok(Node::Whole(value))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Node, E> {
                Ok(i64::try_from(value).map_or(Node::Other, Node::Whole))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_unit<E>(self) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_str<E>(self, value: &str) -> Result<Node, E> {
                Ok(Node::Text(value.into()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
                let mut nodes = Vec::new();
                while let Some(node) = seq.next_element()? {
                    nodes.push(node);
                }
                Ok(Node::List(nodes))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
                let mut names = BTreeSet::new();
                let mut entries = Vec::new();
                while let Some(name) = map.next_key::<String>()? {
                    if !names.insert(name.clone()) {
                        return Err(A::Error::custom("a name is there twice"));
                    }
                    entries.push((name, map.next_value()?));
                }
                Ok(Node::Table(entries))
            }
        }
        deserializer.deserialize_any(Any)
    }
}

/// A value with the name of its field.
#[derive(Debug)]
pub(crate) struct Item {
    pub field: String,
    pub node: Node,
}

/// A table whose fields are taken one by one. [`Table::finish`] refuses what is left.
#[derive(Debug)]
pub(crate) struct Table {
    pub field: String,
    pub entries: Vec<(String, Node)>,
}

impl Table {
    pub fn take(&mut self, reader: &Reader, name: &str, found: &mut Findings) -> Option<Item> {
        let item = self.take_optional(name);
        if item.is_none() {
            // The table's own line: the field has none.
            let mut finding = reader.finding(&join(&self.field, name), "is missing".into());
            finding.line = reader.lines.get(&self.field).copied();
            found.add(finding);
        }
        item
    }

    pub fn take_optional(&mut self, name: &str) -> Option<Item> {
        let at = self.entries.iter().position(|(key, _)| key == name)?;
        Some(Item {
            field: join(&self.field, name),
            node: self.entries.remove(at).1,
        })
    }

    /// Refuses every field that wasn't taken. Its name is the file's own text, so only its place is
    /// given.
    pub fn finish(self, reader: &Reader, found: &mut Findings) {
        for (name, _) in self.entries {
            let line = reader.lines.get(&join(&self.field, &name)).copied();
            found.add(Finding {
                file: Some(reader.file.into()),
                line,
                field: (!self.field.is_empty()).then(|| self.field.clone()),
                message: "has a field the format doesn't know".into(),
            });
        }
    }
}

/// Reads values, and says what is wrong with one and where.
#[derive(Debug, Clone)]
pub(crate) struct Reader {
    file: &'static str,
    lines: BTreeMap<String, usize>,
}

impl Reader {
    pub fn finding(&self, field: &str, message: String) -> Finding {
        Finding {
            file: Some(self.file.into()),
            line: self.lines.get(field).copied(),
            field: Some(field.into()),
            message,
        }
    }

    pub fn refuse(&self, field: &str, message: impl Into<String>, found: &mut Findings) {
        found.add(self.finding(field, message.into()));
    }

    pub fn table(&self, item: Item, found: &mut Findings) -> Option<Table> {
        if let Node::Table(entries) = item.node {
            return Some(Table {
                field: item.field,
                entries,
            });
        }
        self.refuse(&item.field, "must be a table", found);
        None
    }

    pub fn list(&self, item: Item, found: &mut Findings) -> Option<Vec<Item>> {
        let Node::List(nodes) = item.node else {
            self.refuse(&item.field, "must be a list", found);
            return None;
        };
        if nodes.len() > MOST_ENTRIES {
            let message = format!("has more than {MOST_ENTRIES} entries");
            self.refuse(&item.field, message, found);
            return None;
        }
        let item = |(at, node)| Item {
            field: format!("{}[{at}]", item.field),
            node,
        };
        Some(nodes.into_iter().enumerate().map(item).collect())
    }

    pub fn bool(&self, item: Item, found: &mut Findings) -> Option<bool> {
        if let Node::Bool(value) = item.node {
            return Some(value);
        }
        self.refuse(&item.field, "must be true or false", found);
        None
    }

    /// One line of text for people: not blank, no character that isn't allowed, and nothing that
    /// could end or start a comment in `AGENTS.md`.
    pub fn line(&self, item: Item, found: &mut Findings) -> Option<String> {
        let Node::Text(text) = item.node else {
            self.refuse(&item.field, "must be text in quotes", found);
            return None;
        };
        let message = if let Some(c) = text.chars().find(|&c| is_refused(c)) {
            format!(
                "has the character {}, which isn't allowed in one line of text",
                describe(c)
            )
        } else if text.trim().is_empty() {
            "is blank".into()
        } else if text.contains("<!--") || text.contains("-->") {
            "may not hold `<!--` or `-->`".into()
        } else {
            return Some(text);
        };
        self.refuse(&item.field, message, found);
        None
    }

    /// Text of a fixed form. `form` says what it must be.
    pub fn formed<T>(
        &self,
        item: Item,
        form: &str,
        parse: impl Fn(&str) -> Option<T>,
        found: &mut Findings,
    ) -> Option<T> {
        let parsed = match &item.node {
            Node::Text(text) => parse(text),
            _ => None,
        };
        if parsed.is_none() {
            self.refuse(&item.field, format!("must be {form}"), found);
        }
        parsed
    }

    /// A list of texts of a fixed form, none of them twice.
    pub fn formed_list<T: Ord + Clone>(
        &self,
        item: Item,
        form: &str,
        parse: impl Fn(&str) -> Option<T>,
        found: &mut Findings,
    ) -> Option<Vec<T>> {
        let mut values = Vec::new();
        let mut seen = BTreeSet::new();
        for item in self.list(item, found)? {
            let field = item.field.clone();
            if let Some(value) = self.formed(item, form, &parse, found) {
                self.once(&field, &value, &mut seen, found);
                values.push(value);
            }
        }
        Some(values)
    }

    /// Refuses a value that an earlier entry of the same list has.
    pub fn once<T: Ord + Clone>(
        &self,
        field: &str,
        value: &T,
        seen: &mut BTreeSet<T>,
        found: &mut Findings,
    ) {
        if !seen.insert(value.clone()) {
            self.refuse(field, "is the same as an earlier entry", found);
        }
    }
}
