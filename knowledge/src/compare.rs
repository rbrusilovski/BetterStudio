//! What an update would change (roadmap 2G): the copy that waits beside the one in use.
//!
//! It names what differs and never shows how: the names, titles and paths in it are other people's
//! text, and which engine data field changed is all that is said of row 3b.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::error::Result;
use crate::search::{Findings, changed_sides};
use crate::store::{Manifest, Snapshot, unreadable};

/// Everything that differs between two copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    /// The copy in use.
    pub from: Manifest,
    /// The one that waits.
    pub to: Manifest,
    /// Whether only one of them has the engine data. Then nothing here rests on it: a name is
    /// deprecated only when its text says so.
    pub engine_data_differs: bool,
    /// How many names the old one has.
    pub names: usize,
    /// How many pages the old one has.
    pub pages: usize,
    /// Names that only the new one has, each with its kind.
    pub names_added: Vec<String>,
    /// Names that only the old one has.
    pub names_gone: Vec<String>,
    /// Names that only the new one calls deprecated. They aren't in `names_changed` too.
    pub newly_deprecated: Vec<String>,
    /// Names with something else that differs, and what.
    pub names_changed: Vec<ChangedName>,
    /// The ids of pages that only the new one has.
    pub pages_added: Vec<String>,
    /// The ids of pages that only the old one has.
    pub pages_gone: Vec<String>,
    /// The ids of pages whose title or text differs.
    pub pages_changed: Vec<String>,
    /// Those of them that lost more than half of their text.
    pub pages_cut: Vec<String>,
    /// Listed disagreements with a side whose page says something else now, or is gone.
    pub disagreements: Vec<ChangedDisagreement>,
}

/// A name that is in both copies, but not the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedName {
    /// The name with its kind.
    pub name: String,
    /// What differs: `text`, `forms`, or the name of an engine data field.
    pub what: Vec<String>,
}

/// A listed disagreement with a page that changed, so that somebody has to read it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedDisagreement {
    /// What it is about.
    pub about: String,
    /// The ids of its pages that changed anywhere, or are only in one copy.
    pub pages: Vec<String>,
    /// Whether the parts that were compared for the list changed too, not only the rest of a page.
    pub in_its_part: bool,
    /// Our findings on its other side.
    pub findings: Vec<String>,
}

/// Compares `new` with `old`, the copy in use. Both must have been checked for damage.
pub fn compare(old: &Snapshot, new: &Snapshot, findings: &Findings) -> Result<Changes> {
    let engine_data_differs = old.manifest().engine_data != new.manifest().engine_data;
    let with_fields = !engine_data_differs;
    let (old_names, new_names) = (names(old)?, names(new)?);
    let (old_pages, new_pages) = (pages(old)?, pages(new)?);
    let mut newly_deprecated = Vec::new();
    let mut names_changed = Vec::new();
    // The files that anything differs in, those of the reference included.
    let mut files: BTreeSet<&str> = BTreeSet::new();
    for (these, those) in [(&old_names, &new_names), (&new_names, &old_names)] {
        for (name, forms) in these {
            if those
                .get(name)
                .is_none_or(|others| !differs(forms, others, with_fields).is_empty())
            {
                files.extend(forms.iter().map(|form| &*form.file));
            }
        }
    }
    for (name, new) in &new_names {
        let Some(old) = old_names.get(name) else {
            continue;
        };
        if deprecated(new, with_fields) && !deprecated(old, with_fields) {
            newly_deprecated.push(name.shown());
            continue;
        }
        let what = differs(old, new, with_fields);
        if !what.is_empty() {
            let name = name.shown();
            names_changed.push(ChangedName { name, what });
        }
    }
    let both = new_pages.iter().filter(|(id, page)| {
        let old = old_pages.get(*id);
        old.is_some_and(|old| old != *page)
    });
    let pages_changed: Vec<String> = both.map(|(id, _)| id.clone()).collect();
    let cut = |id: &&String| letters(&new_pages[*id]) * 2 < letters(&old_pages[*id]);
    let pages_cut = pages_changed.iter().filter(cut).cloned().collect();
    let pages_added: Vec<String> = only_in(&new_pages, &old_pages).cloned().collect();
    let pages_gone: Vec<String> = only_in(&old_pages, &new_pages).cloned().collect();
    let pages = [&pages_changed, &pages_added, &pages_gone];
    files.extend(pages.into_iter().flatten().map(String::as_str));
    let disagreements = changed_sides(findings, old, new, &files)?;
    Ok(Changes {
        from: old.manifest().clone(),
        to: new.manifest().clone(),
        engine_data_differs,
        names: old_names.len(),
        pages: old_pages.len(),
        names_added: only_in(&new_names, &old_names).map(Name::shown).collect(),
        names_gone: only_in(&old_names, &new_names).map(Name::shown).collect(),
        newly_deprecated,
        names_changed,
        pages_changed,
        pages_cut,
        pages_added,
        pages_gone,
        disagreements,
    })
}

/// How much text a page has. Blanks say nothing.
fn letters([_, _, text]: &[String; 3]) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

fn only_in<'a, K: Ord, V>(
    these: &'a BTreeMap<K, V>,
    those: &'a BTreeMap<K, V>,
) -> impl Iterator<Item = &'a K> {
    these.keys().filter(|key| !those.contains_key(key))
}

/// A name of the reference, the same in every copy that has it. How to ask for it isn't: that
/// depends on what else a copy has.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Name {
    /// The type it is on, or itself.
    owner: String,
    owner_kind: String,
    name: String,
    kind: String,
}

impl Name {
    fn shown(&self) -> String {
        let name = match self.kind.as_str() {
            "enum" => format!("Enum.{}", self.name),
            "enum_item" => format!("Enum.{}.{}", self.owner, self.name),
            "math_operation" => format!("{} {}", self.owner, self.name),
            _ => self.name.clone(),
        };
        format!("{name} ({})", self.kind)
    }
}

/// One of the things with exactly this name, such as a form of a constructor.
#[derive(Debug, Default, PartialEq)]
struct Form {
    /// The id of the file it is in.
    file: String,
    texts: [String; 5],
    /// Row 3b's fields, by name.
    fields: BTreeMap<String, String>,
}

impl Form {
    /// By its message, and `with_fields` by its tags, which are row 3b's.
    fn deprecated(&self, with_fields: bool) -> bool {
        let tags = self.fields.get("tags").filter(|_| with_fields);
        let tags = tags.and_then(|tags| serde_json::from_str::<Vec<Value>>(tags).ok());
        let tagged = tags.is_some_and(|tags| tags.iter().any(|tag| tag == "Deprecated"));
        tagged || !self.texts[2].trim().is_empty()
    }
}

fn deprecated(forms: &[Form], with_fields: bool) -> bool {
    forms.iter().all(|form| form.deprecated(with_fields))
}

fn differs(old: &[Form], new: &[Form], with_fields: bool) -> Vec<String> {
    let mut what = BTreeSet::new();
    if old.len() != new.len() {
        what.insert("forms");
    }
    for (old, new) in old.iter().zip(new) {
        if old.texts != new.texts {
            what.insert("text");
        }
        if with_fields {
            let fields = old.fields.keys().chain(new.fields.keys());
            let changed = fields.filter(|field| old.fields.get(*field) != new.fields.get(*field));
            what.extend(changed.map(String::as_str));
        }
    }
    what.into_iter().map(String::from).collect()
}

fn names(snapshot: &Snapshot) -> Result<BTreeMap<Name, Vec<Form>>> {
    let db = snapshot.db();
    let mut fields: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut read = db
        .prepare("SELECT symbol, field, value FROM engine_data")
        .map_err(unreadable)?;
    let mut rows = read.query([]).map_err(unreadable)?;
    while let Some(row) = rows.next().map_err(unreadable)? {
        let text = |n| row.get::<_, String>(n).map_err(unreadable);
        let of = fields.entry(text(0)?).or_default();
        of.insert(text(1)?, text(2)?);
    }
    let mut read = db
        .prepare(
            "SELECT id, position, kind, name, coalesce(summary, ''), coalesce(description, ''),
             coalesce(deprecation_message, ''), parameter_text, return_text, record
             FROM symbol ORDER BY record, position",
        )
        .map_err(unreadable)?;
    let mut rows = read.query([]).map_err(unreadable)?;
    let mut names: BTreeMap<Name, Vec<Form>> = BTreeMap::new();
    let (mut owner, mut owner_kind) = (String::new(), String::new());
    while let Some(row) = rows.next().map_err(unreadable)? {
        let text = |n| row.get::<_, String>(n).map_err(unreadable);
        let (id, kind, name) = (text(0)?, text(2)?, text(3)?);
        if row.get::<_, i64>(1).map_err(unreadable)? == 0 {
            (owner, owner_kind) = (name.clone(), kind.clone());
        }
        let form = Form {
            file: text(9)?,
            texts: [text(4)?, text(5)?, text(6)?, said(text(7)?), said(text(8)?)],
            fields: fields.remove(&id).unwrap_or_default(),
        };
        let name = Name {
            owner: owner.clone(),
            owner_kind: owner_kind.clone(),
            name,
            kind,
        };
        names.entry(name).or_default().push(form);
    }
    Ok(names)
}

/// A list of texts, or nothing when there is no text in it: a copy without the engine data doesn't
/// have such a list, and in one that does, its field shows how many there are.
fn said(list: String) -> String {
    let texts: Vec<Option<String>> = serde_json::from_str(&list).unwrap_or_default();
    let any = texts.iter().flatten().any(|text| !text.trim().is_empty());
    if any { list } else { String::new() }
}

/// Each page's title and text by its id. The engine reference's own files aren't pages: their
/// names are compared one by one.
fn pages(snapshot: &Snapshot) -> Result<BTreeMap<String, [String; 3]>> {
    let mut read = snapshot
        .db()
        .prepare(
            "SELECT id, title, coalesce(front_matter, ''), text FROM record WHERE kind <> 'engine'",
        )
        .map_err(unreadable)?;
    read.query_map([], |row| {
        Ok((row.get(0)?, [row.get(1)?, row.get(2)?, row.get(3)?]))
    })
    .and_then(Iterator::collect)
    .map_err(unreadable)
}
