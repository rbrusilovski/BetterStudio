//! Every name of the engine reference, and what a person or an agent means by one.
//!
//! **A near miss is never taken for the name.** Names are compared letter by letter, capitals
//! included. What is only close goes in [`Resolved::close`], and nothing else is said about it.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::Status;
use super::near;
use crate::error::Result;
use crate::store::{Snapshot, unreadable};

/// The longest name looked up, in bytes. The longest in the reference has 70 letters.
pub(super) const LONGEST_NAME: usize = 100;
/// The most close names offered.
const MOST_CLOSE: usize = 5;

/// How Roblox's own text writes a name of each kind, such as `Class.Widget`.
const KINDS: [(&str, &str); 5] = [
    ("Class", "class"),
    ("Datatype", "datatype"),
    ("Enum", "enum"),
    ("Library", "library"),
    ("Global", "global"),
];

/// Where a name is in [`Names`].
pub(super) type At = usize;

/// One name of the reference.
#[derive(Debug)]
pub(super) struct Name {
    /// The symbol's id in the snapshot.
    pub id: String,
    /// Its record's id.
    pub record: String,
    pub kind: String,
    /// As the reference writes it, such as `Widget.Speed`.
    pub name: String,
    /// The type it is on; itself for a type.
    pub owner: At,
    /// Without its type: `Speed`.
    short: String,
}

/// The names of one snapshot, and which class inherits from which.
#[derive(Debug, Default)]
pub(super) struct Names {
    all: Vec<Name>,
    /// By the name as written. Not enum items and operators, which are written without their type.
    full: HashMap<String, Vec<At>>,
    /// Members by their short name.
    short: HashMap<String, Vec<At>>,
    /// Each type's members.
    members: HashMap<At, Vec<At>>,
    /// Each class's parents. Empty without engine data.
    parents: HashMap<At, Vec<At>>,
    /// Classes with a parent that isn't in the reference, so what they inherit isn't known.
    orphans: HashSet<At>,
    /// The type of each global variable. Empty without engine data.
    variables: HashMap<At, String>,
    /// What each operator takes: left and right. Empty without engine data.
    operands: HashMap<At, (String, String)>,
    engine_data: bool,
}

/// One thing a name stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hit {
    pub at: At,
    /// The class it was asked on, when that class only inherits it.
    pub inherited_by: Option<At>,
    /// The same name further up, which this one hides.
    pub hides: Vec<At>,
}

/// What a name turned out to be.
#[derive(Debug)]
pub(super) struct Resolved {
    pub status: Status,
    pub hits: Vec<Hit>,
    /// The type that was named and is in the reference.
    pub owner: Option<At>,
    /// Classes below `owner` that do have the name.
    pub on_subclasses: Vec<At>,
    /// Everything else with exactly this name.
    pub elsewhere: Vec<At>,
    pub close: Vec<String>,
    /// More to say than the status does.
    pub note: Option<String>,
}

impl Resolved {
    fn new(status: Status) -> Self {
        Self {
            status,
            hits: Vec::new(),
            owner: None,
            on_subclasses: Vec::new(),
            elsewhere: Vec::new(),
            close: Vec::new(),
            note: None,
        }
    }

    fn not_a_name(why: &str) -> Self {
        Self {
            note: Some(why.into()),
            ..Self::new(Status::NotAName)
        }
    }
}

/// One way to read what was asked.
#[derive(Debug, Clone, Copy)]
struct Reading<'a> {
    kind: Option<&'a str>,
    text: &'a str,
}

impl<'a> Reading<'a> {
    /// The type, `.` or `:`, and the member.
    fn split(self) -> Option<(&'a str, char, &'a str)> {
        let at = self.text.find(['.', ':'])?;
        let sign = self.text[at..].chars().next()?;
        let (owner, member) = (&self.text[..at], &self.text[at + 1..]);
        (!owner.is_empty() && !member.is_empty()).then_some((owner, sign, member))
    }
}

/// `Span * turns`: the two operands and the operator.
fn operation(text: &str) -> Option<(&str, &str, &str)> {
    let operator = ["//", "*", "/", "+", "-"]
        .into_iter()
        .find(|operator| text.contains(operator))?;
    let (left, right) = text.split_once(operator)?;
    let (left, right) = (left.trim(), right.trim());
    let word = |text: &str| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    (word(left) && word(right)).then_some((left, operator, right))
}

/// A call's arguments, such as in `Gizmo.new("Widget")`.
fn has_arguments(text: &str) -> bool {
    text.split_once('(')
        .is_some_and(|(before, _)| before.ends_with(|c: char| c.is_alphanumeric() || c == '_'))
}

impl Names {
    /// Reads every name of `snapshot`.
    pub fn read(snapshot: &Snapshot) -> Result<Self> {
        let mut names = Self {
            engine_data: snapshot.manifest().engine_data,
            ..Self::default()
        };
        let db = snapshot.db();
        let mut read = db
            .prepare(
                "SELECT id, record, kind, name, position FROM symbol ORDER BY record, position",
            )
            .map_err(unreadable)?;
        let mut rows = read.query([]).map_err(unreadable)?;
        let mut owner = 0;
        while let Some(row) = rows.next().map_err(unreadable)? {
            let text = |n| row.get::<_, String>(n).map_err(unreadable);
            let (id, record, kind, name) = (text(0)?, text(1)?, text(2)?, text(3)?);
            let at = names.all.len();
            if row.get::<_, i64>(4).map_err(unreadable)? == 0 {
                owner = at;
            }
            let type_name = if owner == at {
                &name
            } else {
                &names.all[owner].name
            };
            // One of Roblox's names ends in a space.
            let short = name
                .strip_prefix(type_name.as_str())
                .and_then(|rest| rest.strip_prefix(['.', ':']))
                .unwrap_or(&name)
                .trim()
                .to_string();
            if owner != at {
                names.short.entry(short.clone()).or_default().push(at);
                names.members.entry(owner).or_default().push(at);
            }
            if !["enum_item", "math_operation"].contains(&kind.as_str()) {
                let full = name.trim().to_string();
                names.full.entry(full).or_default().push(at);
                // Roblox's text calls a list of globals by its file's name.
                if kind == "global"
                    && let Some((_, file)) = record.rsplit_once('/')
                {
                    let file = file.trim_end_matches(".yaml").to_string();
                    names.full.entry(file).or_default().push(at);
                }
            }
            names.all.push(Name {
                id,
                record,
                kind,
                name,
                owner,
                short,
            });
        }
        names.read_engine_data(snapshot)?;
        Ok(names)
    }

    fn read_engine_data(&mut self, snapshot: &Snapshot) -> Result<()> {
        let ids: HashMap<&str, At> = (0..).zip(&self.all).map(|(at, n)| (&*n.id, at)).collect();
        let mut read = snapshot
            .db()
            .prepare(
                "SELECT e.symbol, e.field, e.value FROM engine_data e JOIN symbol s ON s.id = e.symbol
                 WHERE (s.kind = 'class' AND e.field = 'inherits')
                    OR (s.kind = 'property' AND e.field = 'type' AND s.record IN
                        (SELECT record FROM symbol WHERE kind = 'global'))
                    OR (s.kind = 'math_operation' AND e.field IN ('type_a', 'type_b'))",
            )
            .map_err(unreadable)?;
        let mut rows = read.query([]).map_err(unreadable)?;
        let mut inherits: Vec<(At, String)> = Vec::new();
        while let Some(row) = rows.next().map_err(unreadable)? {
            let text = |n| row.get::<_, String>(n).map_err(unreadable);
            let (id, field, value) = (text(0)?, text(1)?, text(2)?);
            let Some(&at) = ids.get(id.as_str()) else {
                continue;
            };
            let one = || serde_json::from_str::<String>(&value).unwrap_or_default();
            match field.as_str() {
                "inherits" => {
                    let parents = serde_json::from_str::<Option<Vec<String>>>(&value);
                    for parent in parents.ok().flatten().unwrap_or_default() {
                        inherits.push((at, parent));
                    }
                }
                "type" => {
                    self.variables.insert(at, one());
                }
                "type_a" => self.operands.entry(at).or_default().0 = one(),
                _ => self.operands.entry(at).or_default().1 = one(),
            }
        }
        for (class, parent) in inherits {
            let found = self.types(Some("class"), &parent);
            if found.is_empty() {
                self.orphans.insert(class);
            }
            self.parents.entry(class).or_default().extend(found);
        }
        Ok(())
    }

    pub fn get(&self, at: At) -> &Name {
        &self.all[at]
    }

    /// Everything there is, in the snapshot's order.
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// A type's own members, in the reference's order.
    pub fn members(&self, owner: At) -> &[At] {
        self.members.get(&owner).map_or(&[], Vec::as_slice)
    }

    /// The name of a member without its type.
    pub fn short(&self, at: At) -> &str {
        &self.all[at].short
    }

    /// How to ask for exactly this: with the word for its kind in front where the name alone
    /// means more than one thing.
    pub fn ask(&self, at: At) -> String {
        let name = &self.all[at];
        let owner = &self.all[name.owner];
        let prefix = |kind: &str| {
            KINDS
                .iter()
                .find(|(_, k)| *k == kind)
                .map(|(word, _)| *word)
        };
        match name.kind.as_str() {
            "enum" => format!("Enum.{}", name.name),
            "enum_item" => format!("Enum.{}.{}", owner.name, name.name),
            "math_operation" => match self.operands.get(&at) {
                Some((left, right)) => format!("{left} {} {right}", name.name),
                None => format!("{}.{}", owner.name, name.name),
            },
            _ if self.types(None, name.name.trim()).len() > 1 => {
                let word = prefix(&name.kind).unwrap_or_default();
                format!("{word}.{}", name.name)
            }
            _ => name.name.trim().to_string(),
        }
    }

    /// A name with what it is: `Widget.Speed (property)`.
    pub fn label(&self, at: At) -> String {
        format!("{} ({})", self.ask(at), self.all[at].kind)
    }

    /// What `class` inherits from, nearest first.
    pub fn ancestors(&self, class: At) -> Vec<At> {
        let mut found = Vec::new();
        let mut next = self.parents_of(class).to_vec();
        while !next.is_empty() {
            // Seen before: the files would have to say that a class inherits from itself.
            next.retain(|at| *at != class && !found.contains(at));
            found.extend(next.iter().copied());
            next = next
                .iter()
                .flat_map(|at| self.parents_of(*at))
                .copied()
                .collect();
        }
        found
    }

    fn parents_of(&self, class: At) -> &[At] {
        self.parents.get(&class).map_or(&[], Vec::as_slice)
    }

    /// The types called `name`: classes, datatypes, enums, libraries and lists of globals.
    fn types(&self, kind: Option<&str>, name: &str) -> Vec<At> {
        let named = self.full.get(name).into_iter().flatten().copied();
        named
            .filter(|at| self.all[*at].owner == *at)
            .filter(|at| kind.is_none_or(|kind| self.all[*at].kind == kind))
            .collect()
    }

    /// What is called exactly `text`, its type included.
    fn whole(&self, reading: Reading<'_>) -> Vec<At> {
        let Some(kind) = reading.kind else {
            return self.full.get(reading.text).cloned().unwrap_or_default();
        };
        let mut found = self.types(Some(kind), reading.text);
        if kind == "global" {
            let named = self.full.get(reading.text).into_iter().flatten().copied();
            found.extend(named.filter(|at| self.all[self.all[*at].owner].kind == "global"));
        }
        found
    }

    /// `member` on `owner`, or on the nearest class it inherits from.
    fn member(&self, owner: At, sign: char, member: &str) -> Vec<Hit> {
        let on = |class: At| -> Vec<At> {
            let own = self.members(class).iter().copied();
            own.filter(|at| self.all[*at].short == member).collect()
        };
        let mut levels = std::iter::once(owner)
            .chain(self.ancestors(owner))
            .map(|class| (class, on(class)))
            .filter(|(_, found)| !found.is_empty());
        let Some((class, mut found)) = levels.next() else {
            return Vec::new();
        };
        let hides: Vec<At> = levels.flat_map(|(_, found)| found).collect();
        found.sort_by_key(|at| self.sign(*at) != Some(sign));
        let hit = |at| Hit {
            at,
            inherited_by: (class != owner).then_some(owner),
            hides: hides.clone(),
        };
        found.into_iter().map(hit).collect()
    }

    /// The sign between a type and this member, where the reference writes one.
    fn sign(&self, at: At) -> Option<char> {
        let name = &self.all[at];
        let rest = name.name.strip_prefix(&self.all[name.owner].name)?;
        rest.chars().next().filter(|sign| ".:".contains(*sign))
    }

    /// What `asked` is.
    pub fn resolve(&self, asked: &str) -> Resolved {
        let asked = asked.trim();
        if asked.is_empty() {
            return Resolved::not_a_name("it is empty");
        }
        if asked.len() > LONGEST_NAME {
            return Resolved::not_a_name("it is longer than any name in the reference");
        }
        if betterstudio_protocol::ids::escape_invisible(asked) != asked {
            return Resolved::not_a_name("it holds control or invisible characters");
        }
        let text = asked.strip_suffix("()").unwrap_or(asked);
        let mut readings = vec![Reading { kind: None, text }];
        if let Some((word, rest)) = text.split_once('.')
            && let Some((_, kind)) = KINDS.iter().find(|(name, _)| *name == word)
            && !rest.is_empty()
        {
            readings.push(Reading {
                kind: Some(kind),
                text: rest,
            });
        }
        let hits = self.hits(&readings);
        if !hits.is_empty() {
            return self.found(text, hits);
        }
        if let Some((left, operator, right)) = operation(text) {
            return self.operators(left, operator, right);
        }
        if has_arguments(text) {
            return Resolved::not_a_name("leave out the brackets and what is in them");
        }
        // With a word such as `Class.` in front, that is how it was meant.
        let reading = readings[readings.len() - 1];
        match reading.split() {
            Some((_, _, member)) if member.contains(['.', ':']) => Resolved::not_a_name(
                "ask for one type and one member of it, such as `Type.Member`, not for a longer \
                 expression",
            ),
            Some((owner, sign, member)) => self.missing_member(reading.kind, owner, sign, member),
            None if text.contains(char::is_whitespace) => Resolved::not_a_name(
                "this looks up exact names, such as `Type` or `Type.Member`, not questions",
            ),
            None => self.missing_name(reading),
        }
    }

    fn hits(&self, readings: &[Reading<'_>]) -> Vec<Hit> {
        let mut hits: Vec<Hit> = Vec::new();
        let plain = |at| Hit {
            at,
            inherited_by: None,
            hides: self.hidden_by(at),
        };
        for reading in readings {
            hits.extend(self.whole(*reading).into_iter().map(plain));
            if let Some((owner, sign, member)) = reading.split() {
                let owners = self.types(reading.kind, owner);
                hits.extend(owners.iter().flat_map(|at| self.member(*at, sign, member)));
            }
        }
        let mut seen = HashSet::new();
        hits.retain(|hit| seen.insert(hit.at));
        hits
    }

    /// What a member's class inherits under the same name.
    fn hidden_by(&self, at: At) -> Vec<At> {
        let name = &self.all[at];
        if name.owner == at {
            return Vec::new();
        }
        let above = self.ancestors(name.owner).into_iter();
        above
            .flat_map(|class| self.members(class).iter().copied())
            .filter(|other| self.all[*other].short == name.short)
            .collect()
    }

    fn found(&self, text: &str, hits: Vec<Hit>) -> Resolved {
        // A type, or a global: members with that name are something else, but worth knowing of.
        let elsewhere = if text.contains(['.', ':']) {
            Vec::new()
        } else {
            let named = self.short.get(text).into_iter().flatten().copied();
            named
                .filter(|at| hits.iter().all(|h| h.at != *at))
                .collect()
        };
        let asked_sign = text.chars().rev().find(|c| ".:".contains(*c));
        let sign = self.sign(hits[0].at);
        let note = (asked_sign.is_some() && sign.is_some() && asked_sign != sign)
            .then(|| format!("It is written with `{}`.", sign.unwrap_or_default()));
        Resolved {
            owner: None,
            elsewhere,
            note,
            hits,
            ..Resolved::new(Status::Found)
        }
    }

    /// An operator between two types.
    fn operators(&self, left: &str, operator: &str, right: &str) -> Resolved {
        let named = self.short.get(operator).into_iter().flatten().copied();
        let on = [left, right];
        let near: Vec<At> = named
            .filter(|at| on.contains(&self.all[self.all[*at].owner].name.as_str()))
            .collect();
        let exact = |at: &At| {
            let operands = self.operands.get(at);
            operands.is_some_and(|(a, b)| (a.as_str(), b.as_str()) == (left, right))
        };
        let hits: Vec<Hit> = near
            .iter()
            .copied()
            .filter(exact)
            .map(|at| Hit {
                at,
                inherited_by: None,
                hides: Vec::new(),
            })
            .collect();
        let status = match (hits.is_empty(), self.engine_data || near.is_empty()) {
            (false, _) => Status::Found,
            (true, true) => Status::NotInReference,
            (true, false) => Status::CantTell,
        };
        let note = (status == Status::CantTell).then(|| {
            "What each operator takes was removed from this snapshot with the engine data.".into()
        });
        Resolved {
            close: if hits.is_empty() {
                near.iter()
                    .take(MOST_CLOSE)
                    .map(|at| self.label(*at))
                    .collect()
            } else {
                Vec::new()
            },
            hits,
            note,
            ..Resolved::new(status)
        }
    }

    /// `owner` hasn't got `member`, or isn't there itself.
    fn missing_member(
        &self,
        kind: Option<&str>,
        owner: &str,
        sign: char,
        member: &str,
    ) -> Resolved {
        let mut owners = self.types(kind, owner);
        let mut note = None;
        if owners.is_empty()
            && kind.is_none()
            && let Some(variable) = self.variable(owner)
        {
            let Some(of) = self.variables.get(&variable) else {
                return Resolved {
                    elsewhere: self.short.get(member).cloned().unwrap_or_default(),
                    note: Some(format!(
                        "`{owner}` is a global variable, and its type was removed from this \
                         snapshot with the engine data."
                    )),
                    ..Resolved::new(Status::CantTell)
                };
            };
            owners = self.types(None, of);
            note = Some(format!("`{owner}` is a global variable of type `{of}`."));
            let hits: Vec<Hit> = owners
                .iter()
                .flat_map(|at| self.member(*at, sign, member))
                .collect();
            if !hits.is_empty() {
                return Resolved {
                    hits,
                    note,
                    ..Resolved::new(Status::Found)
                };
            }
        }
        let mut elsewhere = self.short.get(member).cloned().unwrap_or_default();
        let Some(&first) = owners.first() else {
            let close = self.close_types(kind, owner, sign, member);
            return Resolved {
                elsewhere,
                close,
                note: Some(format!("There is nothing called `{owner}` in it.")),
                ..Resolved::new(Status::NotInReference)
            };
        };
        let on_subclasses: Vec<At> = {
            let below = |at: &At| {
                let above = self.ancestors(self.all[*at].owner);
                owners.iter().any(|owner| above.contains(owner))
            };
            elsewhere.iter().copied().filter(below).collect()
        };
        elsewhere.retain(|at| !on_subclasses.contains(at));
        // Without the engine data nobody knows what a class inherits.
        let unknown = |at: &At| {
            let class = self.all[*at].kind == "class";
            class && (!self.engine_data || self.lacks_a_parent(*at))
        };
        let status = if elsewhere.is_empty() && on_subclasses.is_empty() {
            Status::NotInReference
        } else if owners.iter().any(unknown) {
            note = Some(format!(
                "Not everything `{owner}` inherits is known here{}.",
                if self.engine_data {
                    ""
                } else {
                    ", because the engine data was removed from it"
                }
            ));
            Status::CantTell
        } else {
            Status::Misplaced
        };
        Resolved {
            owner: Some(first),
            on_subclasses,
            elsewhere,
            close: self.close_members(&owners, member),
            note,
            ..Resolved::new(status)
        }
    }

    fn lacks_a_parent(&self, class: At) -> bool {
        let mut line = std::iter::once(class).chain(self.ancestors(class));
        line.any(|class| self.orphans.contains(&class))
    }

    /// The global variable called `name`.
    fn variable(&self, name: &str) -> Option<At> {
        let named = self.full.get(name).into_iter().flatten().copied();
        let mut named = named.filter(|at| {
            let global = &self.all[*at];
            global.kind == "property" && self.all[global.owner].kind == "global"
        });
        named.next()
    }

    /// A name without a type in front that isn't a type or a global.
    fn missing_name(&self, reading: Reading<'_>) -> Resolved {
        let named = self.short.get(reading.text).cloned().unwrap_or_default();
        if let Some(kind) = reading.kind {
            let other = self.types(None, reading.text);
            let status = if other.is_empty() {
                Status::NotInReference
            } else {
                Status::Misplaced
            };
            return Resolved {
                elsewhere: other.into_iter().chain(named).collect(),
                close: self.close_names(Some(kind), reading.text),
                note: Some(format!(
                    "There is no {kind} called `{}` in it.",
                    reading.text
                )),
                ..Resolved::new(status)
            };
        }
        let places: HashSet<At> = named.iter().map(|at| self.all[*at].owner).collect();
        match places.len() {
            0 => Resolved {
                close: self.close_names(None, reading.text),
                ..Resolved::new(Status::NotInReference)
            },
            1 => Resolved {
                hits: named
                    .into_iter()
                    .map(|at| Hit {
                        at,
                        inherited_by: None,
                        hides: self.hidden_by(at),
                    })
                    .collect(),
                ..Resolved::new(Status::Found)
            },
            _ => Resolved {
                elsewhere: named,
                ..Resolved::new(Status::Several)
            },
        }
    }

    /// Types spelled nearly like `owner`, with `member` where they have it.
    fn close_types(
        &self,
        kind: Option<&str>,
        owner: &str,
        sign: char,
        member: &str,
    ) -> Vec<String> {
        let types = (0..self.all.len()).filter(|at| {
            let name = &self.all[*at];
            name.owner == *at && kind.is_none_or(|kind| name.kind == kind)
        });
        let mut near = near::closest(owner, types.map(|at| (self.all[at].name.as_str(), at)));
        // What has the member is the likelier one.
        near.sort_by_key(|(_, at)| Reverse(!self.member(*at, sign, member).is_empty()));
        near.truncate(MOST_CLOSE);
        near.into_iter()
            .map(|(_, at)| match self.member(at, sign, member).first() {
                Some(hit) => self.label(hit.at),
                None => self.label(at),
            })
            .collect()
    }

    /// Members spelled nearly like `member`: `owners`' own and inherited ones first.
    fn close_members(&self, owners: &[At], member: &str) -> Vec<String> {
        let here = owners
            .iter()
            .flat_map(|at| std::iter::once(*at).chain(self.ancestors(*at)))
            .flat_map(|at| self.members(at).iter().copied())
            .map(|at| (self.short(at), at));
        let near = near::closest(member, here).into_iter();
        let mut close: Vec<String> = near.map(|(_, at)| self.label(at)).collect();
        if close.is_empty() && !self.short.contains_key(member) {
            close = self.close_shorts(member);
        }
        dedup(close)
    }

    /// Members of any type spelled nearly like `member`, each spelling once.
    fn close_shorts(&self, member: &str) -> Vec<String> {
        let shorts = self.short.iter().map(|(short, at)| (short.as_str(), at));
        let near = near::closest(member, shorts).into_iter();
        near.map(|(short, at)| match at.as_slice() {
            [one] => self.label(*one),
            many => format!("{short} ({} members)", many.len()),
        })
        .collect()
    }

    fn close_names(&self, kind: Option<&str>, text: &str) -> Vec<String> {
        let types = (0..self.all.len()).filter(|at| {
            let name = &self.all[*at];
            name.owner == *at && kind.is_none_or(|kind| name.kind == kind)
        });
        let types = types.map(|at| (self.all[at].name.as_str(), at));
        let near = near::closest(text, types).into_iter();
        let mut close: Vec<String> = near.map(|(_, at)| self.label(at)).collect();
        if kind.is_none() {
            close.extend(self.close_shorts(text));
        }
        dedup(close)
    }
}

fn dedup(mut close: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    close.retain(|label| seen.insert(label.clone()));
    close.truncate(MOST_CLOSE);
    close
}
