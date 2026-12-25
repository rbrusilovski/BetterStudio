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
pub(crate) const LONGEST_NAME: usize = 100;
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

/// The word Roblox puts in front of an enum's name, and its datatype for one enum. `Enum.Finish`
/// is a value of that type.
const ENUM: &str = "Enum";
/// The class that gives out services, as do those that inherit from it.
const PROVIDER: &str = "ServiceProvider";
/// The class of the whole game. Its page doesn't list the services it gives out, and those of the
/// other classes that do name theirs.
const WHOLE_GAME: &str = "DataModel";
/// The classes that give out settings. What their pages name isn't the game's. Of any other class
/// this isn't believed, or a new page could take services away from the game.
const SETTINGS: [&str; 2] = ["UserSettings", "GlobalSettings"];
/// How the page of a service says that it is one of Studio's settings, which aren't the game's.
const STUDIO_SETTINGS: &str = "Studio's settings";
/// Objects of a class with this method have children, which code can also reach by their names.
const HAS_CHILDREN: &str = "FindFirstChild";
/// Roblox's tag for a service.
const SERVICE: &str = "Service";

/// Where a name is in [`Names`].
pub(crate) type At = usize;

/// One name of the reference.
#[derive(Debug)]
pub(crate) struct Name {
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
pub(crate) struct Names {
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
    /// Classes tagged as services. Empty without engine data.
    services: HashSet<At>,
    /// The services that each class that gives them out names on its page. Empty without engine
    /// data.
    given: HashMap<At, Vec<At>>,
    /// The services whose own page puts them in Studio's settings. Empty without engine data.
    studio_settings: HashSet<At>,
    /// What each operator takes: left and right. Empty without engine data.
    operands: HashMap<At, (String, String)>,
    engine_data: bool,
    /// Names that several types have.
    several_types: HashSet<String>,
    /// Every character that a name has.
    letters: HashSet<char>,
}

/// One thing a name stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub at: At,
    /// The class it was asked on, when that class only inherits it.
    pub inherited_by: Option<At>,
    /// The same name further up, which this one hides.
    pub hides: Vec<At>,
}

/// What a name turned out to be.
#[derive(Debug)]
pub(crate) struct Resolved {
    pub status: Status,
    pub hits: Vec<Hit>,
    /// Classes below `owner` that do have the name.
    pub on_subclasses: Vec<At>,
    /// Everything else with exactly this name.
    pub elsewhere: Vec<At>,
    pub close: Vec<String>,
    /// What to say of the hits in place of what they are.
    pub lead: Option<String>,
    /// More to say than the status does.
    pub note: Option<String>,
}

impl Resolved {
    fn new(status: Status) -> Self {
        Self {
            status,
            hits: Vec::new(),
            on_subclasses: Vec::new(),
            elsewhere: Vec::new(),
            close: Vec::new(),
            lead: None,
            note: None,
        }
    }

    fn with_elsewhere(self, elsewhere: Vec<At>) -> Self {
        Self { elsewhere, ..self }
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

/// Whether `text` has only what plain names are made of.
fn is_plain(text: &str) -> bool {
    let fits = |c: char| c.is_alphanumeric() || "_.:".contains(c);
    text.chars().all(fits)
}

/// The longest type or capability that a sentence of ours repeats.
const LONGEST_WORD: usize = 40;

/// Whether `text` from a source is a short, plain name, so that it can stand in a sentence of ours.
/// Anything else could be a sentence that reads like one.
pub(crate) fn is_plain_word(text: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (1..=LONGEST_WORD).contains(&text.len()) && text.chars().all(fits)
}

/// A variable's type, for a sentence of ours.
fn in_words(of_type: &str) -> String {
    if is_plain_word(of_type) {
        format!("type `{of_type}`")
    } else {
        "a type that its page gives".into()
    }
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
            if kind != "math_operation" {
                names.letters.extend(name.chars());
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
        let mut types = HashSet::new();
        for (at, name) in names.all.iter().enumerate() {
            let called = name.name.trim();
            if name.owner == at && !types.insert(called) {
                names.several_types.insert(called.to_string());
            }
        }
        names.read_engine_data(snapshot)?;
        names.read_given(snapshot)?;
        Ok(names)
    }

    fn read_engine_data(&mut self, snapshot: &Snapshot) -> Result<()> {
        let ids: HashMap<&str, At> = (0..).zip(&self.all).map(|(at, n)| (&*n.id, at)).collect();
        let mut read = snapshot
            .db()
            .prepare(
                "SELECT e.symbol, e.field, e.value FROM engine_data e JOIN symbol s ON s.id = e.symbol
                 WHERE (s.kind = 'class' AND e.field IN ('inherits', 'tags'))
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
                "tags" => {
                    let tags = serde_json::from_str::<Option<Vec<String>>>(&value);
                    let tags = tags.ok().flatten().unwrap_or_default();
                    if tags.iter().any(|tag| tag == SERVICE) {
                        self.services.insert(at);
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
        // They stand in the name that an operator is shown by.
        let plain = |(left, right): &(String, String)| is_plain_word(left) && is_plain_word(right);
        self.operands.retain(|_, operands| plain(operands));
        Ok(())
    }

    /// Which services the pages of the classes that give services out name. Roblox's text writes a
    /// class as `Class.Widget`, or `Class.Widget|other words`.
    fn read_given(&mut self, snapshot: &Snapshot) -> Result<()> {
        if self.services.is_empty() {
            return Ok(());
        }
        let mut called: HashMap<String, Vec<At>> = HashMap::new();
        for service in &self.services {
            let name = self.all[*service].name.clone();
            called.entry(name).or_default().push(*service);
        }
        for at in 0..self.all.len() {
            let gives = self.provides(at);
            if !gives && !self.services.contains(&at) {
                continue;
            }
            let text: String = snapshot
                .db()
                .query_row(
                    "SELECT coalesce(summary, '') || ' ' || coalesce(description, '')
                     FROM symbol WHERE id = ?1",
                    [&self.all[at].id],
                    |row| row.get(0),
                )
                .map_err(unreadable)?;
            let words: Vec<&str> = text.split_whitespace().collect();
            if self.services.contains(&at) && words.join(" ").contains(STUDIO_SETTINGS) {
                self.studio_settings.insert(at);
            }
            if !gives {
                continue;
            }
            let named: HashSet<&str> = text
                .split("Class.")
                .skip(1)
                .filter_map(|rest| {
                    rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                })
                .collect();
            let of = named.into_iter().filter_map(|name| called.get(name));
            let of: Vec<At> = of.flatten().copied().collect();
            self.given.insert(at, of);
        }
        Ok(())
    }

    /// Whether `class` gives out services.
    pub fn provides(&self, class: At) -> bool {
        let named = |at: At, name: &str| self.all[at].kind == "class" && self.all[at].name == name;
        named(class, WHOLE_GAME)
            || SETTINGS.iter().any(|name| named(class, name))
            || named(class, PROVIDER)
            || self
                .ancestors(class)
                .into_iter()
                .any(|at| named(at, PROVIDER))
    }

    /// Whether `service` counts as one of `giver`'s: its page names it, or it is the whole game's
    /// and neither its own page nor that of a class for settings says something else.
    pub fn gives(&self, giver: At, service: At) -> bool {
        let names = |at: &At| self.given.get(at).is_some_and(|of| of.contains(&service));
        let for_settings = |at: &&At| SETTINGS.contains(&self.all[**at].name.as_str());
        names(&giver)
            || (self.all[giver].name == WHOLE_GAME
                && !self.studio_settings.contains(&service)
                && !self.given.keys().filter(for_settings).any(names))
    }

    pub fn get(&self, at: At) -> &Name {
        &self.all[at]
    }

    /// Whether the snapshot still has the engine data: without it nobody knows what a class
    /// inherits.
    pub fn has_engine_data(&self) -> bool {
        self.engine_data
    }

    /// The type of a global variable, as the reference writes it.
    pub fn type_of_variable(&self, variable: At) -> Option<&str> {
        self.variables.get(&variable).map(String::as_str)
    }

    /// Whether the reference marks a class as a service.
    pub fn is_service(&self, class: At) -> bool {
        self.services.contains(&class)
    }

    /// Whether `class` is the one that gives out services by their names.
    pub fn is_provider(&self, class: At) -> bool {
        self.all[class].name == PROVIDER
    }

    /// The service called `name` that `giver` gives out.
    pub fn service_of(&self, giver: At, name: &str) -> Option<At> {
        let named = self.types(Some("class"), name).into_iter();
        let mut services = named.filter(|at| self.is_service(*at) && self.gives(giver, *at));
        services.next().filter(|_| self.provides(giver))
    }

    /// What an operator takes, left and right.
    pub fn operands_of(&self, operator: At) -> Option<(&str, &str)> {
        let (left, right) = self.operands.get(&operator)?;
        Some((left, right))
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
            _ if self.several_types.contains(name.name.trim()) => {
                let word = prefix(&name.kind).unwrap_or_default();
                format!("{word}.{}", name.name)
            }
            // `Enum:Method` alone reads as a call on the global variable `Enum`.
            _ if name.owner != at && self.variable(&owner.name).is_some() => {
                let word = prefix(&owner.kind).unwrap_or_default();
                format!("{word}.{}", name.name.trim())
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
        // Each class once, whatever the files say: they could let two classes inherit from each
        // other, or name one class again and again.
        let mut seen = HashSet::from([class]);
        let mut found: Vec<At> = Vec::new();
        let mut of = Some(class);
        let mut next = 0;
        while let Some(class) = of {
            let parents = self.parents_of(class).iter().copied();
            found.extend(parents.filter(|at| seen.insert(*at)));
            of = found.get(next).copied();
            next += 1;
        }
        found
    }

    fn parents_of(&self, class: At) -> &[At] {
        self.parents.get(&class).map_or(&[], Vec::as_slice)
    }

    /// The types called `name`: classes, datatypes, enums, libraries and lists of globals.
    pub fn types(&self, kind: Option<&str>, name: &str) -> Vec<At> {
        let named = self.full.get(name).into_iter().flatten().copied();
        named
            .filter(|at| self.all[*at].owner == *at)
            .filter(|at| kind.is_none_or(|kind| self.all[*at].kind == kind))
            .collect()
    }

    /// The types called `name` that a variable can hold a value of. An enum or a list of globals with
    /// the name of a class doesn't come between.
    fn types_of_values(&self, name: &str) -> Vec<At> {
        let mut found = self.types(None, name);
        found.retain(|at| ["class", "datatype"].contains(&self.all[*at].kind.as_str()));
        found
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
    pub fn member(&self, owner: At, sign: char, member: &str) -> Vec<Hit> {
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
    pub fn sign(&self, at: At) -> Option<char> {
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
        // Globals can be written with `Global.` in front, the variable `Enum` too.
        let text = match text.strip_prefix("Global.") {
            Some(rest)
                if rest
                    .strip_prefix(ENUM)
                    .is_some_and(|rest| rest.starts_with(['.', ':'])) =>
            {
                rest
            }
            _ => text,
        };
        let readings = Self::readings(text);
        if let Some(there) = self.there(text, &readings) {
            return there;
        }
        if let Some((left, operator, right)) = operation(text) {
            return self.operators(left, operator, right);
        }
        if has_arguments(text) {
            return Resolved::not_a_name("leave out the brackets and what is in them");
        }
        if text.starts_with(['.', ':']) || text.ends_with(['.', ':']) {
            return Resolved::not_a_name("a part of the name is missing");
        }
        // With a word such as `Class.` in front, that is how it was meant.
        let reading = readings[readings.len() - 1];
        if !is_plain(text) {
            return self.odd(reading);
        }
        match reading.split() {
            Some((_, _, member)) if member.contains(['.', ':']) => Resolved::not_a_name(
                "ask for one type and one member of it, such as `Type.Member`, not for a longer \
                 expression",
            ),
            Some((owner, sign, member)) => self.missing_member(reading.kind, owner, sign, member),
            None => self.missing_name(reading),
        }
    }

    /// What has exactly the name `asked`, such as `Widget.Speed`, or `Speed` where only one type
    /// has it. This is much quicker than [`Names::resolve`], which also looks for what is meant
    /// when nothing has it.
    pub fn exactly(&self, asked: &str) -> Vec<Hit> {
        match self.there(asked, &Self::readings(asked)) {
            Some(there) => there.hits,
            None => self.on_one_type(asked),
        }
    }

    /// The ways to read `text`: as a name, and with a word such as `Class.` in front of one.
    fn readings(text: &str) -> Vec<Reading<'_>> {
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
        readings
    }

    fn there(&self, text: &str, readings: &[Reading<'_>]) -> Option<Resolved> {
        let hits = self.hits(readings);
        if !hits.is_empty() {
            let why = self.same_as_a_variable(text, &hits);
            return Some(self.found(text, hits, why));
        }
        readings.iter().find_map(|reading| self.through(*reading))
    }

    /// Text with a character that plain names never have. A few of Roblox's properties have spaces
    /// and signs, so it can still be one of those, by its short name or spelled a little wrong.
    fn odd(&self, reading: Reading<'_>) -> Resolved {
        if reading.kind.is_none() && self.short.contains_key(reading.text) {
            return self.missing_name(reading);
        }
        let used = |c: char| is_plain(c.encode_utf8(&mut [0; 4])) || self.letters.contains(&c);
        // Only members have such characters, never a type.
        if reading.text.chars().all(used)
            && let Some((owner, sign, member)) = reading.split()
            && is_plain(owner)
        {
            let named = self.short.get(member).into_iter().flatten();
            if named.clone().any(|at| self.all[*at].kind == "property") {
                return self.missing_member(reading.kind, owner, sign, member);
            }
            let owners = self.types(reading.kind, owner);
            let all = owners.iter().flat_map(|at| self.with_inherited(*at));
            let odd = all.filter(|at| !is_plain(self.short(*at)));
            let near = near::closest(member, odd.map(|at| (self.short(at), at)));
            if !near.is_empty() {
                return self.missing_member(reading.kind, owner, sign, member);
            }
        }
        Resolved::not_a_name(
            "this looks up exact names, such as `Type` or `Type.Member`, not questions or code",
        )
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

    /// The types that `owner` is a value of, when it is one, and how that is.
    fn value_types(&self, kind: Option<&str>, owner: &str) -> Vec<(Vec<At>, String)> {
        let mut found = Vec::new();
        if kind.is_none_or(|kind| kind == "global")
            && let Some(variable) = self.variable(owner)
            && let Some(of) = self.variables.get(&variable)
        {
            let why = format!("`{owner}` is a global variable of {}.", in_words(of));
            found.push((self.types_of_values(of), why));
        }
        if self
            .types(kind, owner)
            .iter()
            .any(|at| self.all[*at].kind == "enum")
        {
            let why = format!(
                "`{ENUM}.{owner}` is one enum, and this is of the datatype for one enum, \
                 `{ENUM}`: it works on `{ENUM}.{owner}` itself."
            );
            found.push((self.types(Some("datatype"), ENUM), why));
        }
        found
    }

    /// A member of what the name in front is a value of, such as a global variable's type.
    fn through(&self, reading: Reading<'_>) -> Option<Resolved> {
        let (owner, sign, member) = reading.split()?;
        for (types, why) in self.value_types(reading.kind, owner) {
            let hits = types.iter().flat_map(|at| self.member(*at, sign, member));
            let hits: Vec<Hit> = hits.collect();
            if !hits.is_empty() {
                return Some(self.found(reading.text, hits, Some(why)));
            }
        }
        None
    }

    /// Says so when the type in `text` has the name of a global variable that is something else.
    /// The word `Enum` in front of an enum isn't such a type.
    fn same_as_a_variable(&self, text: &str, hits: &[Hit]) -> Option<String> {
        let (owner, _, _) = Reading { kind: None, text }.split()?;
        let of = self.variables.get(&self.variable(owner)?)?;
        let types = self.types(None, owner);
        let on = hits.iter().find_map(|hit| {
            let class = hit.inherited_by.unwrap_or(self.all[hit.at].owner);
            (class != hit.at && types.contains(&class)).then_some(class)
        })?;
        let kind = &self.all[on].kind;
        (of != owner).then(|| {
            format!(
                "Here `{owner}` is the {kind}. The global variable `{owner}` is of another type{}.",
                if is_plain_word(of) {
                    format!(", `{of}`")
                } else {
                    String::new()
                }
            )
        })
    }

    fn found(&self, text: &str, hits: Vec<Hit>, why: Option<String>) -> Resolved {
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
        let written = (asked_sign.is_some() && sign.is_some() && asked_sign != sign)
            .then(|| format!("It is written with `{}`.", sign.unwrap_or_default()));
        let note = join([why, written]);
        Resolved {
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
        let mut elsewhere = self.called(member);
        let mut notes = Vec::new();
        let mut owners = self.types(kind, owner);
        let variable = self.variable(owner);
        let variable = variable.filter(|_| kind.is_none_or(|kind| kind == "global"));
        if let Some(variable) = variable {
            let of = self.variables.get(&variable);
            let types = of.map_or(Vec::new(), |of| self.types_of_values(of));
            // Nobody can say what such a variable holds.
            if types.is_empty() {
                let why = match of {
                    Some(of) => format!(
                        "`{owner}` is a global variable of {}, and the reference has no page about \
                         what that holds.",
                        in_words(of)
                    ),
                    None => format!(
                        "`{owner}` is a global variable, and its type was removed from this \
                         snapshot with the engine data."
                    ),
                };
                return Resolved {
                    elsewhere,
                    note: Some(why),
                    ..Resolved::new(Status::CantTell)
                };
            }
            notes.extend(of.map(|of| {
                let of = in_words(of);
                format!("`{owner}` is a global variable of {of}.")
            }));
            owners.extend(types);
        }
        if owners.is_empty() {
            // Meant for a type of another kind: what that has comes first.
            let others = self.types(None, owner).into_iter();
            let meant = others.flat_map(|at| self.member(at, sign, member));
            let mut first: Vec<At> = meant.map(|hit| hit.at).collect();
            elsewhere.retain(|at| !first.contains(at));
            first.extend(elsewhere);
            return Resolved {
                close: self.close_types(kind, owner, sign, member),
                note: Some(self.not_a_type(kind, owner)),
                ..Resolved::new(if first.is_empty() {
                    Status::NotInReference
                } else {
                    Status::Misplaced
                })
            }
            .with_elsewhere(first);
        }
        let classes = self.types(Some("class"), member);
        let service = classes.iter().find(|at| self.services.contains(at));
        if let Some(service) = service
            && let Some(giver) = owners.iter().find(|at| self.gives(**at, *service))
        {
            elsewhere.retain(|at| at != service);
            let giver = &self.all[*giver].name;
            return Resolved {
                hits: vec![Hit {
                    at: *service,
                    inherited_by: None,
                    hides: Vec::new(),
                }],
                lead: Some(format!(
                    "`{member}` is a service: a class of its own, not a member of `{giver}`"
                )),
                note: Some(format!(
                    "Scripts ask for a service by its name, but Roblox keeps some for itself or \
                     for plugins: read the page of `{member}` first. `{owner}.{member}` can reach \
                     it only as a child with that name."
                )),
                ..Resolved::new(Status::Found)
            }
            .with_elsewhere(elsewhere);
        }
        let on_subclasses: Vec<At> = {
            let below = |at: &At| {
                let above = self.ancestors(self.all[*at].owner);
                self.all[*at].owner != *at && owners.iter().any(|owner| above.contains(owner))
            };
            elsewhere.iter().copied().filter(below).collect()
        };
        elsewhere.retain(|at| !on_subclasses.contains(at));
        if let Some(service) = service
            && owners.iter().any(|at| self.provides(*at))
        {
            let mut givers: Vec<&str> = (self.given.iter())
                .filter(|(_, of)| of.contains(service))
                .map(|(at, _)| self.all[*at].name.as_str())
                .collect();
            givers.sort_unstable();
            if let Some(giver) = givers.first() {
                notes.push(format!(
                    "`{member}` is a service, but one that the reference puts under `{giver}`."
                ));
            } else if self.studio_settings.contains(service) {
                notes.push(format!(
                    "`{member}` is a service that its own page describes as one of Roblox Studio's \
                     settings. The reference doesn't say what gives it out."
                ));
            }
        }
        // A name in code can be a child's, which no reference can list.
        if sign == '.'
            && (variable.is_some() || !classes.is_empty())
            && owners.iter().any(|at| self.has(*at, HAS_CHILDREN))
        {
            notes.push(format!(
                "Code can also reach an object's children by name, so this can't say whether there \
                 is a child called `{member}`."
            ));
        }
        // Without the engine data nobody knows what a class inherits.
        let unknown = |at: &At| {
            let class = self.all[*at].kind == "class";
            class && (!self.engine_data || self.lacks_a_parent(*at))
        };
        let status = if elsewhere.is_empty() && on_subclasses.is_empty() {
            Status::NotInReference
        } else if owners.iter().any(unknown) {
            notes.push(format!(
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
            on_subclasses,
            close: self.close_members(&owners, member),
            note: join(notes),
            ..Resolved::new(status)
        }
        .with_elsewhere(elsewhere)
    }

    /// Why `owner` isn't a type to look a member up on.
    fn not_a_type(&self, kind: Option<&str>, owner: &str) -> String {
        let named = self.called(owner);
        if named.is_empty() {
            return format!("There is nothing called `{owner}` in it.");
        }
        let some: Vec<String> = named.iter().take(3).map(|at| self.label(*at)).collect();
        let more = match named.len() - some.len() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let some = some.join(", ");
        let is_type = named.iter().any(|at| self.all[*at].owner == *at);
        let is_global = |at: &At| self.all[self.all[*at].owner].kind == "global";
        // What `Global.` is in front of needn't be a list of globals: a variable has members.
        let not = match kind {
            Some("global") if is_type && named.iter().any(is_global) => {
                return format!("`{owner}` is in it as {some}{more}.");
            }
            Some("global") if is_type => "global",
            None | Some("global") => "type",
            Some(kind) => kind,
        };
        let a = if not == "enum" { "an" } else { "a" };
        format!("`{owner}` is in it only as {some}{more}, not as {a} {not}.")
    }

    /// Everything called exactly `name`: types, then members and globals.
    pub fn called(&self, name: &str) -> Vec<At> {
        let mut found = self.types(None, name);
        found.extend(self.short.get(name).into_iter().flatten());
        found
    }

    /// Whether objects of `owner` have a member called `member`.
    pub fn has(&self, owner: At, member: &str) -> bool {
        self.with_inherited(owner)
            .any(|at| self.short(at) == member)
    }

    /// The members of `owner` and of every class above it.
    fn with_inherited(&self, owner: At) -> impl Iterator<Item = At> + '_ {
        std::iter::once(owner)
            .chain(self.ancestors(owner))
            .flat_map(|at| self.members(at).iter().copied())
    }

    /// The type whose name is `word` in other capitals, such as `GizmoService` for `gizmoservice`.
    /// Only names of several words: `part` or `model` in a sentence needn't be the class.
    pub fn type_in_other_capitals(&self, word: &str) -> Option<String> {
        let several = |name: &str| {
            let small_then_capital =
                |pair: &[u8]| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase();
            name.as_bytes().windows(2).any(small_then_capital)
        };
        if several(word) {
            return None;
        }
        let mut all = self.all.iter().enumerate();
        all.find(|(at, name)| {
            name.owner == *at && name.name.eq_ignore_ascii_case(word) && several(&name.name)
        })
        .map(|(_, name)| name.name.clone())
    }

    /// Whether a type, a member or a global has exactly this name, and not only items of enums.
    pub fn has_more_than_items(&self, word: &str) -> bool {
        let mut short = self.short.get(word).into_iter().flatten();
        self.full.contains_key(word) || short.any(|at| self.all[*at].kind != "enum_item")
    }

    /// Whether a type has exactly this name.
    pub fn is_type(&self, word: &str) -> bool {
        !self.types(None, word).is_empty()
    }

    /// Whether anything has the last part of `name`. Without that, nothing has all of it, and
    /// this is much quicker to say than [`Names::resolve`], which also looks for close names.
    pub fn can_have(&self, name: &str) -> bool {
        let last = name.rsplit(['.', ':']).next().unwrap_or(name);
        self.short.contains_key(last) || self.full.contains_key(last)
    }

    pub fn lacks_a_parent(&self, class: At) -> bool {
        let mut line = std::iter::once(class).chain(self.ancestors(class));
        line.any(|class| self.orphans.contains(&class))
    }

    /// The global variable called `name`.
    pub fn variable(&self, name: &str) -> Option<At> {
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
            let elsewhere = self.called(reading.text);
            let status = if elsewhere.is_empty() {
                Status::NotInReference
            } else {
                Status::Misplaced
            };
            return Resolved {
                elsewhere,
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
                hits: self.on_one_type(reading.text),
                ..Resolved::new(Status::Found)
            },
            _ => Resolved {
                elsewhere: named,
                ..Resolved::new(Status::Several)
            },
        }
    }

    /// The members called `short` without their type, when only one type has any.
    fn on_one_type(&self, short: &str) -> Vec<Hit> {
        let named = self.short.get(short).into_iter().flatten();
        let places: HashSet<At> = named.clone().map(|at| self.all[*at].owner).collect();
        if places.len() != 1 {
            return Vec::new();
        }
        let hit = |at: &At| Hit {
            at: *at,
            inherited_by: None,
            hides: self.hidden_by(*at),
        };
        named.map(hit).collect()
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
        near.sort_by_cached_key(|(_, at)| Reverse(!self.member(*at, sign, member).is_empty()));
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
            .flat_map(|at| self.with_inherited(*at))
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

/// The sentences there are, as one text.
fn join(sentences: impl IntoIterator<Item = impl Into<Option<String>>>) -> Option<String> {
    let all: Vec<String> = sentences.into_iter().filter_map(Into::into).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

fn dedup(mut close: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    close.retain(|label| seen.insert(label.clone()));
    close.truncate(MOST_CLOSE);
    close
}
