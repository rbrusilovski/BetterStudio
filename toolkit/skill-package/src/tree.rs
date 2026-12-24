//! `skill.toml`, `licenses.json`, the lock file and a project's changes as one kind of tree, and taking it apart field
//! by field. Written by hand rather than derived, because a derived error repeats what the file
//! says.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};
use std::panic::resume_unwind;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

use crate::FORMAT_VERSION;
use crate::finding::{Finding, Findings, Reason, Refused};
use crate::text::{describe, is_refused};

/// The most entries a list may have. It must never go down (see [`crate::MOST_FILES`]).
const MOST_ENTRIES: usize = 100;

/// How far lists and tables inside each other are looked into. The format goes four deep, as in
/// `tools[0].versions[1]`. What is deeper is in a field the format doesn't know.
const MOST_DEPTH: usize = 8;

/// The stack for reading TOML. The TOML reader stops at 80 tables inside each other and at names of
/// 80 parts, but both together make 6,400 levels. It goes down a level for each when it throws them
/// away, which it also does by itself, for a field given twice or a fault further on. A thread's
/// usual stack is as small as 1 MB, and running out ends the whole program. In a debug build the
/// deepest file takes about 6 MB. Only what is used takes memory.
const TOML_STACK: usize = 32 * 1024 * 1024;

/// A value and the line it is on: that of its name in a table, and its own in a list.
///
/// A file decides how many of these there are and how long the names are, so a node holds no more
/// than that. The full name of a field is only made for a field the format has.
#[derive(Debug)]
pub(crate) struct Node {
    pub line: usize,
    pub value: Value,
}

#[derive(Debug)]
pub(crate) enum Value {
    Text(String),
    Whole(i64),
    Bool(bool),
    List(Vec<Node>),
    Table(Vec<(String, Node)>),
    /// Anything the format has no use for: a date, a number with a point, JSON's `null`.
    Other,
}

/// A file taken apart.
pub(crate) struct Document {
    file: String,
    root: Value,
}

impl Document {
    pub fn from_toml(file: &str, text: &str) -> Result<Self, Refused> {
        let read = || {
            let lines = Lines::of(text);
            match DeTable::parse(text) {
                Ok(table) => Ok(from_toml_table(table.get_ref(), &lines, MOST_DEPTH)),
                // Its own words aren't repeated: they could quote the file.
                Err(err) => Err(err.span().map(|span| lines.at(span.start))),
            }
        };
        let thread = std::thread::Builder::new().stack_size(TOML_STACK);
        let root = std::thread::scope(|scope| {
            let read = thread.spawn_scoped(scope, read)?;
            Ok(read.join().unwrap_or_else(|panic| resume_unwind(panic)))
        });
        let root = root
            .map_err(|err| Refused::unreadable(Some(file), &err))?
            .map_err(|line| broken(file, line, "isn't valid TOML, or gives a field twice"))?;
        Ok(Self {
            file: file.into(),
            root,
        })
    }

    pub fn from_json(file: &str, text: &str) -> Result<Self, Refused> {
        let line = Cell::new(1);
        let mut json = serde_json::Deserializer::from_reader(ByLine {
            left: text.as_bytes(),
            line: &line,
            ended: false,
        });
        let read = JsonNode(&line).deserialize(&mut json);
        let root = read.and_then(|node| json.end().map(|()| node.value));
        let root = root.map_err(|err| {
            let message = if err.is_data() {
                "gives the same name twice"
            } else {
                "isn't valid JSON"
            };
            broken(file, Some(err.line()), message)
        })?;
        Ok(Self {
            file: file.into(),
            root,
        })
    }

    /// The top table, once its `format_version` is one we read. That is looked at first, so a
    /// newer file is called newer and not broken.
    pub fn open(self, found: &mut Findings) -> Result<(Reader, Table), Refused> {
        let Value::Table(entries) = self.root else {
            return Err(broken(&self.file, None, "must be a table of fields"));
        };
        let reader = Reader(RefCell::new(Places {
            file: self.file,
            lines: BTreeMap::new(),
        }));
        let mut top = Table {
            field: String::new(),
            line: None,
            entries,
        };
        if let Some(item) = top.take(&reader, "format_version", found) {
            match item.node.value {
                Value::Whole(FORMAT_VERSION) => {}
                Value::Whole(newer) if newer > FORMAT_VERSION => {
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
        message: message.into(),
        ..Finding::default()
    };
    Refused::one(Reason::Broken, finding)
}

/// Where each line of a text ends, so that a whole file of values doesn't mean counting from the
/// top for each.
struct Lines(Vec<usize>);

impl Lines {
    fn of(text: &str) -> Self {
        Self(text.match_indices('\n').map(|(at, _)| at).collect())
    }

    /// The line, from 1, that byte `at` is on.
    fn at(&self, at: usize) -> usize {
        1 + self.0.partition_point(|&end| end < at)
    }
}

fn from_toml_table(table: &DeTable<'_>, lines: &Lines, depth: usize) -> Value {
    let entry = |(key, value): (&Spanned<_>, &Spanned<_>)| {
        let key: &Spanned<DeString<'_>> = key;
        let node = Node {
            line: lines.at(key.span().start),
            value: from_toml_value(value.get_ref(), lines, depth - 1),
        };
        (key.get_ref().to_string(), node)
    };
    Value::Table(table.iter().map(entry).collect())
}

/// `depth` is how many more levels are looked into.
fn from_toml_value(value: &DeValue<'_>, lines: &Lines, depth: usize) -> Value {
    match value {
        DeValue::Array(_) | DeValue::Table(_) if depth == 0 => Value::Other,
        DeValue::String(value) => Value::Text(value.to_string()),
        DeValue::Integer(value) => {
            i64::from_str_radix(value.as_str(), value.radix()).map_or(Value::Other, Value::Whole)
        }
        DeValue::Boolean(value) => Value::Bool(*value),
        DeValue::Array(values) => {
            let node = |value: &Spanned<DeValue<'_>>| Node {
                line: lines.at(value.span().start),
                value: from_toml_value(value.get_ref(), lines, depth - 1),
            };
            Value::List(values.iter().map(node).collect())
        }
        DeValue::Table(table) => from_toml_table(table, lines, depth),
        DeValue::Float(_) | DeValue::Datetime(_) => Value::Other,
    }
}

fn join(field: &str, name: &str) -> String {
    if field.is_empty() {
        name.into()
    } else {
        format!("{field}.{name}")
    }
}

/// JSON's bytes one at a time, and the line of the last one. `serde_json` looks at most one byte
/// ahead, so a line feed is counted only when the byte after it is taken.
struct ByLine<'a> {
    left: &'a [u8],
    line: &'a Cell<usize>,
    ended: bool,
}

impl Read for ByLine<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let (Some((&byte, left)), Some(into)) = (self.left.split_first(), into.first_mut()) else {
            return Ok(0);
        };
        if self.ended {
            self.line.set(self.line.get() + 1);
        }
        self.ended = byte == b'\n';
        self.left = left;
        *into = byte;
        Ok(1)
    }
}

/// Reads JSON as it is, except that a name given twice is an error: a reader that keeps the first
/// and one that keeps the last would see two different files. It holds the line being read.
#[derive(Clone, Copy)]
struct JsonNode<'a>(&'a Cell<usize>);

impl JsonNode<'_> {
    fn node<E>(self, value: Value) -> Result<Node, E> {
        let line = self.0.get();
        Ok(Node { line, value })
    }
}

impl<'de> DeserializeSeed<'de> for JsonNode<'_> {
    type Value = Node;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for JsonNode<'_> {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, value: bool) -> Result<Node, E> {
        self.node(Value::Bool(value))
    }
    fn visit_i64<E>(self, value: i64) -> Result<Node, E> {
        self.node(Value::Whole(value))
    }
    fn visit_u64<E>(self, value: u64) -> Result<Node, E> {
        self.node(i64::try_from(value).map_or(Value::Other, Value::Whole))
    }
    fn visit_f64<E>(self, _: f64) -> Result<Node, E> {
        self.node(Value::Other)
    }
    fn visit_unit<E>(self) -> Result<Node, E> {
        self.node(Value::Other)
    }
    fn visit_str<E>(self, value: &str) -> Result<Node, E> {
        self.node(Value::Text(value.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let line = self.0.get();
        let mut nodes = Vec::new();
        while let Some(node) = seq.next_element_seed(self)? {
            nodes.push(node);
        }
        let value = Value::List(nodes);
        Ok(Node { line, value })
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let line = self.0.get();
        let mut names = BTreeSet::new();
        let mut entries = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            if !names.insert(name.clone()) {
                return Err(A::Error::custom("a name is there twice"));
            }
            let line = self.0.get();
            let value = map.next_value_seed(self)?.value;
            entries.push((name, Node { line, value }));
        }
        let value = Value::Table(entries);
        Ok(Node { line, value })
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
    /// None for the file's top table.
    pub line: Option<usize>,
    pub entries: Vec<(String, Node)>,
}

impl Table {
    pub fn take(&mut self, reader: &Reader, name: &str, found: &mut Findings) -> Option<Item> {
        let item = self.take_optional(reader, name);
        if item.is_none() {
            // The table's own line: the field has none.
            let mut finding = reader.finding(&join(&self.field, name), "is missing".into());
            finding.line = self.line;
            found.add(finding);
        }
        item
    }

    pub fn take_optional(&mut self, reader: &Reader, name: &str) -> Option<Item> {
        let at = self.entries.iter().position(|(key, _)| key == name)?;
        let node = self.entries.swap_remove(at).1;
        Some(reader.item(join(&self.field, name), node))
    }

    /// Refuses every field that wasn't taken. Its name is the file's own text, so only its place is
    /// given.
    pub fn finish(mut self, reader: &Reader, found: &mut Findings) {
        self.entries.sort_by_key(|(_, node)| node.line);
        for (_, node) in self.entries {
            found.add(Finding {
                file: Some(reader.0.borrow().file.clone()),
                line: Some(node.line),
                field: (!self.field.is_empty()).then(|| self.field.clone()),
                message: "has a field the format doesn't know".into(),
                ..Finding::default()
            });
        }
    }
}

/// The line of every field that was read, for what is said about the file later.
#[derive(Debug, Clone)]
pub(crate) struct Places {
    file: String,
    lines: BTreeMap<String, usize>,
}

impl Places {
    pub fn finding(&self, field: &str, message: String) -> Finding {
        Finding {
            file: Some(self.file.clone()),
            line: self.line(field),
            field: Some(field.into()),
            message,
            ..Finding::default()
        }
    }

    pub fn refuse(&self, field: &str, message: impl Into<String>, found: &mut Findings) {
        found.add(self.finding(field, message.into()));
    }

    pub fn line(&self, field: &str) -> Option<usize> {
        self.lines.get(field).copied()
    }
}

/// Reads values, and says what is wrong with one and where. It notes the line of each field it
/// comes to. Those are the format's own fields and lists of at most [`MOST_ENTRIES`], so their names
/// are short, and there are never more of them than values in the file.
#[derive(Debug)]
pub(crate) struct Reader(RefCell<Places>);

impl Reader {
    pub fn into_places(self) -> Places {
        self.0.into_inner()
    }

    pub fn item(&self, field: String, node: Node) -> Item {
        let mut places = self.0.borrow_mut();
        places.lines.insert(field.clone(), node.line);
        Item { field, node }
    }

    pub fn finding(&self, field: &str, message: String) -> Finding {
        self.0.borrow().finding(field, message)
    }

    pub fn refuse(&self, field: &str, message: impl Into<String>, found: &mut Findings) {
        self.0.borrow().refuse(field, message, found);
    }

    pub fn table(&self, item: Item, found: &mut Findings) -> Option<Table> {
        if let Value::Table(entries) = item.node.value {
            return Some(Table {
                field: item.field,
                line: Some(item.node.line),
                entries,
            });
        }
        self.refuse(&item.field, "must be a table", found);
        None
    }

    pub fn list(&self, item: Item, found: &mut Findings) -> Option<Vec<Item>> {
        let Value::List(nodes) = item.node.value else {
            self.refuse(&item.field, "must be a list", found);
            return None;
        };
        if nodes.len() > MOST_ENTRIES {
            let message = format!("has more than {MOST_ENTRIES} entries");
            self.refuse(&item.field, message, found);
            return None;
        }
        let item = |(at, node)| self.item(format!("{}[{at}]", item.field), node);
        Some(nodes.into_iter().enumerate().map(item).collect())
    }

    pub fn bool(&self, item: Item, found: &mut Findings) -> Option<bool> {
        if let Value::Bool(value) = item.node.value {
            return Some(value);
        }
        self.refuse(&item.field, "must be true or false", found);
        None
    }

    /// One line of text for people: not blank, no character that isn't allowed, and nothing that
    /// could end or start a comment in `AGENTS.md`.
    pub fn line(&self, item: Item, found: &mut Findings) -> Option<String> {
        let Value::Text(text) = item.node.value else {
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
        let parsed = match &item.node.value {
            Value::Text(text) => parse(text),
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
