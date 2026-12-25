//! What each expression of a script is, and whether Roblox's reference has the names it uses.
//!
//! Every question about a name goes to the lookup's [`Names`]. **A false mistake is worse than an
//! unsure**, because an agent will "fix" code that worked. So a type is only taken as known when
//! every way to get there says the same, and a name is only a mistake when nothing the script
//! could mean would make it right.
//!
//! The expressions are in one list, with their parts before them, so going through it takes no
//! recursion. It is gone through twice: a variable can get its value further down than where a
//! function uses it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rusqlite::OptionalExtension as _;

use super::access;
use super::old_names;
use super::script::{self, Def, Kind, Node, NodeId, Operator, Script, Span, Type, Use, VarId};
use super::{KnownKind, Reason, Verdict};
use crate::error::Result;
use crate::lookup::names::{At, LONGEST_NAME, Names};
use crate::lookup::near;
use crate::store::{Snapshot, unreadable};

/// A variable that is set more often than this can be anything. It also keeps a long script with
/// one busy variable from taking long.
const MOST_DEFINITIONS: usize = 16;

/// How deep lists of lists are followed. A script can make each variable's type a list of the one
/// before, so there is no end to it otherwise.
const MOST_LISTS: usize = 4;

/// How often a script is gone through at most until everything has its type. Each time settles what
/// is one function further up.
const MOST_SWEEPS: usize = 8;

/// How many places of a script are looked at in all for what its variables with a written type get.
/// The types of those that come after that don't count.
const MOST_PLACES: usize = 1_000_000;

/// The library functions that write into a list they are given.
const WRITE_INTO: [&str; 3] = ["table.insert", "table.move", "rawset"];

/// Those that give back what they are given, or give it to who runs the rest of a coroutine.
const HAND_OVER: [&str; 2] = ["assert", "coroutine.yield"];

/// Those that give back the table they are given, or a new one with the same in it.
const GIVE_BACK: [&str; 3] = ["assert", "table.clone", "table.freeze"];

/// Those that give what is in the table they are given.
const TAKE_OUT: [&str; 2] = ["table.remove", "table.unpack"];

/// What a call with a class's name gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gives {
    /// A new object of that class and no other.
    New,
    Service,
    /// An object of that class or one below it.
    AtLeast,
    /// Something else, such as `true`.
    Other,
}

/// The types Luau itself has. None of them is Roblox's, so the reference doesn't list them.
const LUAU_TYPES: [&str; 39] = [
    "any",
    "boolean",
    "buffer",
    "never",
    "nil",
    "number",
    "integer",
    "string",
    "table",
    "thread",
    "unknown",
    "userdata",
    "vector",
    "add",
    "sub",
    "mul",
    "div",
    "idiv",
    "mod",
    "pow",
    "unm",
    "concat",
    "len",
    "eq",
    "lt",
    "le",
    "keyof",
    "rawkeyof",
    "index",
    "rawget",
    "setmetatable",
    "getmetatable",
    "metatable",
    "union",
    "intersect",
    "refine",
    "singleton",
    "and",
    "or",
];

/// How the reference writes types that aren't names, and that no script can write that way.
const NOTATION: [&str; 16] = [
    "Array",
    "BinaryString",
    "Dictionary",
    "Function",
    "Instances",
    "List",
    "Map",
    "Tuple",
    "Variant",
    "bool",
    "double",
    "float",
    "function",
    "int",
    "int64",
    "void",
];

/// What an expression is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Ty {
    /// The text doesn't say.
    Unknown,
    Nil,
    /// A number, a function and so on: nothing of Roblox's.
    Plain,
    /// A `SharedTable`, by that datatype. Its keys are the script's own, as a table's are.
    Shared(At),
    /// A table the script makes. With a metatable, it can have more than what the script puts in.
    Own {
        metatable: bool,
    },
    /// A text, and which where that is known.
    Text(Option<Span>),
    List {
        of: Box<Ty>,
        /// Whether Roblox gives it, and not only the script says so. Then it has no members.
        given: bool,
    },
    Object {
        class: At,
        /// Not of a class below it.
        exact: bool,
    },
    /// What a name that isn't a member gives, if the script works at all: a child with that name.
    /// It is at least of this class.
    Child(At),
    /// A value of a datatype.
    Value(At),
    /// A datatype or library itself.
    Table(At),
    /// `Enum`
    Enums,
    /// `Enum.Finish`
    Enum(At),
    /// `Enum.Finish.Matte`
    Item,
    /// An event. `None` when it gives something else on some classes that the object can be of.
    Event(Option<At>),
    Function(At),
}

/// By what something is put into a table or read from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key<'a> {
    /// The text doesn't say.
    Any,
    Number(usize),
    Name(&'a str),
}

/// Something that can be in a table, or that has something in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum What {
    Node(NodeId),
    /// What is put into the table of this variable, but not the table itself.
    In(VarId),
}

/// `place[key][key] = what`. Without a key, everything in `what` is in `place` too.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Put<'a> {
    place: What,
    keys: Vec<Key<'a>>,
    what: What,
}

/// What a finding is about, to say more of it later.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum About {
    /// A name that isn't there.
    Missing {
        /// The type it was expected on.
        on: Option<At>,
        /// How to ask the lookup for it.
        asked: String,
    },
    /// Something in the reference.
    Entry(At),
    /// Using or setting something in the reference, which this kind of script may not.
    Use { of: At, sets: bool },
    /// A name that only classes below this one have, and none of them for every script.
    ClosedBelow {
        class: At,
        /// How to ask the lookup for it.
        asked: String,
        /// The one of them with the least against it.
        of: At,
        sets: bool,
        /// Whether it can just as well be a child with that name.
        maybe_child: bool,
    },
    /// What can be an old name, where today's isn't for this script either.
    OldName {
        class: At,
        /// How to ask the lookup for today's name.
        asked: String,
        /// The one with that name that has the least against it.
        of: At,
        sets: bool,
    },
    /// Something the reference can't settle about this member of a type.
    Type {
        /// The type.
        of: At,
        /// The member, or the beginning of a very long one.
        member: String,
    },
    /// Only what the script has there.
    Itself,
}

/// Something to tell about the script.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub reason: Reason,
    /// The same, but for a [`Reason::WrittenType`] what it is if that type is true.
    pub why: Reason,
    pub about: About,
    /// Where the name starts.
    pub at: usize,
    pub written: Span,
}

/// What became of every use of an API.
#[derive(Debug, Default)]
pub(super) struct Judged {
    pub found: Vec<Found>,
    /// How many uses could be judged.
    pub judged: usize,
    /// How many couldn't.
    pub unsure: usize,
}

/// What the script does to the lists that Roblox gives it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Writes {
    /// Variables whose list is given to functions nobody knows, or kept somewhere else too. Anything
    /// can be done to it there.
    given_away: HashSet<VarId>,
    /// Variables whose list gets something that isn't what Roblox put in it.
    changed: HashSet<VarId>,
    /// Variables whose list gets keys that may be names.
    keyed: HashSet<VarId>,
    /// What the lists hold that are changed in another way than by a variable.
    items: Vec<Ty>,
}

/// `name` or, if it is longer than any name there is, enough of it to show that.
fn begins(name: &str) -> &str {
    &name[..name.floor_char_boundary(name.len().min(2 * LONGEST_NAME))]
}

/// Judges `script`, whose text is `text`.
pub(super) fn judge(
    snapshot: &Snapshot,
    names: &Names,
    text: &str,
    script: &Script,
    kind: KnownKind,
) -> Result<Judged> {
    let mut judge = Judge {
        snapshot,
        names,
        text,
        script,
        script_kind: kind,
        against: HashMap::new(),
        types: Vec::with_capacity(script.nodes.len()),
        reports: false,
        end: script.judged_until.unwrap_or(text.len() + 1),
        found: HashMap::new(),
        judged: Judged::default(),
        fields: HashMap::new(),
        written_types: HashMap::new(),
        members: HashMap::new(),
        old_members: HashMap::new(),
        by_old_name: HashSet::new(),
        without_entry: HashMap::new(),
        // With these, every global can be something else.
        own_environment: script.nodes.iter().any(|node| {
            matches!(node.kind, Kind::Global)
                && ["getfenv", "setfenv"].contains(&&text[node.name.clone()])
        }),
        tables: Vec::new(),
        same: (0..script.vars.len()).collect(),
        with_metatable: HashSet::new(),
        used_elsewhere: HashSet::new(),
        above: RefCell::default(),
        differing: HashMap::new(),
        mentioned: None,
        writes: Writes::default(),
        known_writes: Writes::default(),
        lists_unsure: false,
        fitting: Vec::new(),
        on_trust: Vec::new(),
        covered: HashMap::new(),
    };
    judge.same_variables();
    let all = (0..names.len()).filter(|at| names.get(*at).owner == *at);
    let all = all.filter(|at| ["datatype", "library"].contains(&judge.kind(*at)));
    judge.tables = all.filter(|at| judge.is_a_table(*at)).collect();
    // What is written into a list further down can also be in it up here, in a loop or in a function
    // that runs later, and so in everything that comes from it. So nothing is told before all types
    // fit all writes.
    let mut settled = false;
    for _ in 0..MOST_SWEEPS {
        settled = judge.sweep(false)?;
        if settled {
            break;
        }
    }
    if !settled {
        judge.lists_unsure = true;
        judge.types.clear();
        judge.sweep(false)?;
        judge.sweep(false)?;
    }
    judge.on_trust = judge.rest_on_written_types()?;
    judge.sweep(true)?;
    judge.type_names()?;
    let mut judged = judge.judged;
    judged.found = judge.found.into_values().collect();
    Ok(judged)
}

struct Judge<'a> {
    snapshot: &'a Snapshot,
    names: &'a Names,
    text: &'a str,
    script: &'a Script,
    script_kind: KnownKind,
    /// What stands against using or setting the entries asked about so far.
    against: HashMap<(At, bool), Option<Reason>>,
    /// What each expression is, as far as this has come.
    types: Vec<Ty>,
    /// Whether what is found now counts.
    reports: bool,
    /// Where the part of the script that could be read ends.
    end: usize,
    /// By the expression it is about. A type's name has its place after all of them.
    found: HashMap<NodeId, Found>,
    judged: Judged,
    fields: HashMap<(At, &'static str), Option<serde_json::Value>>,
    /// What the reference's types are here.
    written_types: HashMap<String, Ty>,
    /// The members found, by type and name.
    members: HashMap<(At, char, &'a str), Vec<At>>,
    /// The members found by an old name, in the same way.
    old_members: HashMap<(At, char, &'a str), Vec<At>>,
    /// The expressions that have a member by an old name that Studio still takes.
    by_old_name: HashSet<NodeId>,
    /// The expressions that call a method that the reference has no entry for with `.`, and what it
    /// is a method of.
    without_entry: HashMap<NodeId, At>,
    own_environment: bool,
    /// The datatypes and libraries that a script can reach by their names.
    tables: Vec<At>,
    /// For each variable another one, or itself, that can have the same list in it.
    same: Vec<VarId>,
    /// Those that are given to `setmetatable`.
    with_metatable: HashSet<VarId>,
    /// Those that another function uses than the one that declares them.
    used_elsewhere: HashSet<VarId>,
    /// What the classes asked about so far inherit from.
    above: RefCell<HashMap<At, Rc<[At]>>>,
    /// Whether an event of a class gives something else on classes below it.
    differing: HashMap<(At, At), bool>,
    /// The names that the reference uses itself, once they are needed.
    mentioned: Option<Mentioned>,
    /// The writes seen this time through, and the time before.
    writes: Writes,
    known_writes: Writes,
    /// Whether nothing is known about what is in a list, because the types never settled.
    lists_unsure: bool,
    /// What the script puts into the lists of variables without changing what is known of them.
    fitting: Vec<(VarId, NodeId)>,
    /// For each expression, whether what it is rests on a type that can be untrue.
    on_trust: Vec<bool>,
    /// What isn't told, because a finding further on in the same expression says enough.
    covered: HashMap<NodeId, Found>,
}

impl<'a> Judge<'a> {
    /// What `class` inherits from, nearest first.
    fn above(&self, class: At) -> Rc<[At]> {
        let mut known = self.above.borrow_mut();
        let above = known.entry(class);
        Rc::clone(above.or_insert_with(|| self.names.ancestors(class).into()))
    }

    /// Goes through all expressions, and says whether that changed nothing.
    fn sweep(&mut self, reports: bool) -> Result<bool> {
        self.by_old_name.clear();
        self.without_entry.clear();
        let script = self.script;
        let before = std::mem::take(&mut self.types);
        self.fitting.clear();
        for id in &script.stored {
            self.gives_away(*id);
        }
        for id in &script.returned {
            for var in self.variables_in(*id) {
                // Without that, nothing uses it after the function has returned it.
                if self.used_elsewhere.contains(&self.same[var]) {
                    self.writes.given_away.insert(self.same[var]);
                }
            }
        }
        for (id, node) in script.nodes.iter().enumerate() {
            // From where the script can't be read on, nothing is certain enough to report.
            self.reports = reports && node.start.max(node.name.start) < self.end;
            let of = self.expression(id, node, &before)?;
            self.types.push(of);
        }
        let writes = std::mem::take(&mut self.writes);
        let settled = before == self.types && writes == self.known_writes;
        self.known_writes = writes;
        Ok(settled)
    }

    /// Finds the variables that can have the same list in them: `local same = list`.
    fn same_variables(&mut self) {
        for (var, variable) in self.script.vars.iter().enumerate() {
            for def in &variable.defs {
                if let Def::Value(id) = def {
                    for other in self.variables_in(*id) {
                        let (a, b) = (self.first_of(var), self.first_of(other));
                        self.same[a.max(b)] = a.min(b);
                    }
                }
            }
        }
        for var in 0..self.same.len() {
            self.same[var] = self.first_of(var);
            if self.script.vars[var].has_metatable {
                self.with_metatable.insert(self.same[var]);
            }
            if self.script.vars[var].is_used_elsewhere {
                self.used_elsewhere.insert(self.same[var]);
            }
        }
    }

    /// The one that stands for all that can have the same list.
    fn first_of(&mut self, mut var: VarId) -> VarId {
        while self.same[var] != var {
            self.same[var] = self.same[self.same[var]];
            var = self.same[var];
        }
        var
    }

    /// The variables whose value this expression can be itself, such as `a or b`.
    fn variables_in(&self, id: NodeId) -> Vec<VarId> {
        let mut found = Vec::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            match &self.script.nodes[id].kind {
                Kind::Local { var, .. } => found.push(*var),
                Kind::OneOf(all) => open.extend(all),
                Kind::Binary {
                    operator: Operator::And | Operator::Or,
                    left,
                    right,
                } => open.extend([left, right]),
                _ => {}
            }
        }
        found
    }

    /// Remembers that something nobody knows can write into this from now on.
    fn gives_away(&mut self, id: NodeId) {
        for var in self.variables_in(id) {
            self.writes.given_away.insert(self.same[var]);
        }
    }

    /// The variable with this list, or with the list of lists it is in.
    fn list_behind(&self, mut id: NodeId) -> Option<VarId> {
        while let Kind::Element { on, .. } = self.script.nodes[id].kind {
            id = on;
        }
        match self.script.nodes[id].kind {
            Kind::Local { var, .. } => Some(self.same[var]),
            _ => None,
        }
    }

    /// Remembers that the script writes into `list`, and what: `None` for what can't be told.
    fn writes_into(&mut self, list: NodeId, from: Option<NodeId>, before: &[Ty]) {
        let Ty::List { of, .. } = self.types[list].clone() else {
            // Where nobody knows what it is, it can be the list of another variable.
            if let Kind::Local { var, .. } = self.script.nodes[list].kind
                && self.types[list] == Ty::Unknown
            {
                self.writes.changed.insert(self.same[var]);
            }
            return;
        };
        let value = from.map_or(Ty::Unknown, |from| self.known(from, before));
        if self.fits(&value, &of) {
            if let (Some(var), Some(from)) = (self.list_behind(list), from) {
                self.fitting.push((var, from));
            }
            return;
        }
        match self.script.nodes[list].kind {
            Kind::Local { var, .. } => {
                self.writes.changed.insert(self.same[var]);
            }
            _ if !self.writes.items.contains(&of) => self.writes.items.push(*of),
            _ => {}
        }
    }

    /// Whether everything that is known of `of` is also true of `value`.
    fn fits(&self, value: &Ty, of: &Ty) -> bool {
        match (value, of) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => false,
            (Ty::Nil, _) | (Ty::Text(_), Ty::Text(None)) => true,
            (
                Ty::Object { class, .. },
                Ty::Object {
                    class: above,
                    exact: false,
                },
            ) => class == above || self.above(*class).contains(above),
            (value, of) => value == of,
        }
    }

    fn slice(&self, span: &Span) -> &'a str {
        &self.text[span.clone()]
    }

    /// A value of a datatype.
    fn value(&self, datatype: At) -> Ty {
        match &*self.names.get(datatype).name {
            "SharedTable" => Ty::Shared(datatype),
            _ => Ty::Value(datatype),
        }
    }

    /// What is in a list of `of`.
    fn item(&self, of: Ty) -> Ty {
        match self.lists_unsure || self.known_writes.items.contains(&of) {
            true => Ty::Unknown,
            false => of,
        }
    }

    /// A type that is already known: from this time through or, for what comes later, from the
    /// one before.
    fn known(&self, id: NodeId, before: &[Ty]) -> Ty {
        let of = self.types.get(id).or_else(|| before.get(id));
        of.cloned().unwrap_or(Ty::Unknown)
    }

    fn expression(&mut self, id: NodeId, node: &'a Node, before: &[Ty]) -> Result<Ty> {
        Ok(match &node.kind {
            Kind::Nil => Ty::Nil,
            Kind::Plain => Ty::Plain,
            Kind::Text(text) => Ty::Text(text.clone()),
            Kind::Table(_) => Ty::Own { metatable: false },
            Kind::Unknown => Ty::Unknown,
            Kind::Local {
                var,
                fact,
                elsewhere,
            } => {
                let classes = self.classes_by_is_a(*var, *fact, *elsewhere);
                self.local(*var, classes, before)?
            }
            Kind::Global => self.global(id, self.slice(&node.name))?,
            Kind::Member { on, sign, usage } => {
                let name = self.slice(&node.name);
                self.member(id, *on, *sign, name, *usage)?
            }
            Kind::Element { on, key, usage } => {
                if *usage == Use::Set {
                    self.sets_element(id, *on, *key, before);
                }
                self.element(id, *on, *key, *usage)?
            }
            Kind::Call { callee, args } => self.call(id, *callee, args, before)?,
            Kind::Binary {
                operator,
                left,
                right,
            } => self.binary(*operator, *left, *right)?,
            Kind::Minus(of) => match &self.types[*of] {
                Ty::Value(at) => Ty::Value(*at),
                Ty::Plain => Ty::Plain,
                _ => Ty::Unknown,
            },
            Kind::OneOf(all) => {
                let all: Vec<Ty> = all.iter().map(|id| self.types[*id].clone()).collect();
                self.one_of(all)
            }
            Kind::Cast(_, of) => self.script_type(of)?,
        })
    }

    // What things are.

    /// What fits all of these: the same, or the class above the others. `nil` counts for nothing,
    /// because nothing can be read from it.
    fn one_of(&self, all: Vec<Ty>) -> Ty {
        let mut all = all.into_iter().filter(|of| *of != Ty::Nil);
        let Some(mut one) = all.next() else {
            return Ty::Nil;
        };
        for other in all {
            one = match (one, other) {
                (a, b) if a == b => a,
                (Ty::Text(_), Ty::Text(_)) => Ty::Text(None),
                (Ty::Object { class: a, .. }, Ty::Object { class: b, .. }) => {
                    let (above_a, above_b) = (self.above(a), self.above(b));
                    let mut line = std::iter::once(a).chain(above_a.iter().copied());
                    let Some(class) = line.find(|at| *at == b || above_b.contains(at)) else {
                        return Ty::Unknown;
                    };
                    Ty::Object {
                        class,
                        exact: false,
                    }
                }
                _ => return Ty::Unknown,
            };
        }
        one
    }

    /// The classes that the `IsA`s around a use of this variable say, from the innermost out.
    fn classes_by_is_a(&self, var: VarId, fact: Option<usize>, elsewhere: bool) -> Vec<&'a str> {
        let script = self.script;
        let variable = &script.vars[var];
        let holds = !variable.is_set_again || !(variable.is_set_elsewhere || elsewhere);
        let mut fact = fact.filter(|_| holds);
        let mut classes = Vec::new();
        while let Some(at) = fact {
            let fact_here = &script.facts[at];
            if !fact_here.spoiled {
                classes.push(self.slice(&fact_here.class));
            }
            fact = fact_here.outer;
        }
        classes
    }

    fn local(&mut self, var: VarId, classes: Vec<&str>, before: &[Ty]) -> Result<Ty> {
        let script = self.script;
        let variable = &script.vars[var];
        let mut of = match &variable.annotation {
            Some(of) => self.script_type(of)?,
            None if variable.defs.len() > MOST_DEFINITIONS => Ty::Unknown,
            None => {
                let mut all = Vec::new();
                for def in &variable.defs {
                    all.push(self.definition(def, before)?);
                    if all.last() == Some(&Ty::Unknown) {
                        break;
                    }
                }
                self.one_of(all)
            }
        };
        let same = self.same[var];
        if self.with_metatable.contains(&same) {
            of = match of {
                Ty::Own { .. } => Ty::Own { metatable: true },
                _ => Ty::Unknown,
            };
        }
        let writes = &self.known_writes;
        if (writes.given_away.contains(&same) || writes.changed.contains(&same))
            && let Ty::List { of: item, .. } = &mut of
        {
            **item = Ty::Unknown;
        }
        // From the outermost `IsA` to the innermost.
        for name in classes.into_iter().rev() {
            let Some(&class) = self.names.types(Some("class"), name).first() else {
                return Ok(Ty::Unknown);
            };
            let narrowed = Ty::Object {
                class,
                exact: false,
            };
            of = match of {
                Ty::Object { class: known, .. }
                    if known == class || self.above(known).contains(&class) =>
                {
                    of
                }
                Ty::Object {
                    class: known,
                    exact: false,
                } if self.above(class).contains(&known) => narrowed,
                Ty::Unknown | Ty::Child(_) => narrowed,
                _ => Ty::Unknown,
            };
        }
        Ok(of)
    }

    fn definition(&mut self, def: &Def, before: &[Ty]) -> Result<Ty> {
        Ok(match def {
            Def::Nil => Ty::Nil,
            Def::Unknown => Ty::Unknown,
            Def::Value(id) => self.known(*id, before),
            Def::Index(over) => match self.known(*over, before) {
                Ty::List { .. } if !self.can_have_names(*over) => Ty::Plain,
                _ => Ty::Unknown,
            },
            Def::Item(over) => match self.known(*over, before) {
                Ty::List { of, .. } => self.item(*of),
                _ => Ty::Unknown,
            },
            Def::Itself(on) => match self.known(*on, before) {
                Ty::Own { .. } => Ty::Own { metatable: true },
                _ => Ty::Unknown,
            },
            Def::Event(event, number) => match self.known(*event, before) {
                Ty::Event(Some(at)) => {
                    let parameters = self.field(at, "parameters")?;
                    let of = parameters
                        .as_ref()
                        .and_then(|all| all.get(number)?.get("type")?.as_str().map(String::from));
                    of.map_or(Ty::Unknown, |of| self.written_type(&of))
                }
                _ => Ty::Unknown,
            },
        })
    }

    /// A type as the script writes it.
    fn script_type(&mut self, of: &Type) -> Result<Ty> {
        Ok(match of {
            Type::Any => Ty::Unknown,
            // A type says less than the expression it is taken from.
            Type::Of(id) => match self.types.get(*id) {
                Some(Ty::Object { class, .. } | Ty::Child(class)) => Ty::Object {
                    class: *class,
                    exact: false,
                },
                Some(Ty::Text(_)) => Ty::Text(None),
                of => of.cloned().unwrap_or(Ty::Unknown),
            },
            Type::List(of) => {
                let of = self.script_type(of)?;
                let mut inner = &of;
                let mut lists = 1;
                while let Ty::List { of, .. } = inner {
                    inner = of;
                    lists += 1;
                }
                if lists > MOST_LISTS {
                    return Ok(Ty::Unknown);
                }
                Ty::List {
                    of: Box::new(of),
                    given: false,
                }
            }
            Type::Enum(name) => match self.names.types(Some("enum"), self.slice(name)).first() {
                Some(_) => Ty::Item,
                None => Ty::Unknown,
            },
            Type::Named(name) => {
                let name = self.slice(name);
                if self.script.own_types.contains(name) {
                    return Ok(Ty::Unknown);
                }
                match name {
                    "string" => Ty::Text(None),
                    "nil" => Ty::Nil,
                    "number" | "boolean" => Ty::Plain,
                    // Only as `Enum.Finish` is an enum's name a type in a script.
                    _ if self.names.types(Some("enum"), name).is_empty() => self.written_type(name),
                    _ => match self.names.types(Some("class"), name).first() {
                        Some(&class) => Ty::Object {
                            class,
                            exact: false,
                        },
                        None => (self.names.types(Some("datatype"), name).first())
                            .map_or(Ty::Unknown, |at| self.value(*at)),
                    },
                }
            }
        })
    }

    /// A type as the reference writes it, such as `Widget?` or `List<Widget>`.
    fn written_type(&mut self, of: &str) -> Ty {
        if let Some(known) = self.written_types.get(of) {
            return known.clone();
        }
        let found = self.read_type(of);
        self.written_types.insert(of.into(), found.clone());
        found
    }

    fn read_type(&self, of: &str) -> Ty {
        let of = of.trim();
        let of = of.strip_suffix('?').unwrap_or(of);
        let of = of.strip_suffix("| nil").unwrap_or(of).trim();
        let inside = (of.strip_prefix("List<").or(of.strip_prefix("Array<")))
            .and_then(|rest| rest.strip_suffix('>'))
            .or_else(|| of.strip_prefix('{')?.strip_suffix('}'));
        if let Some(inside) = inside {
            let plain = |c: char| c.is_alphanumeric() || "._? ".contains(c);
            return if inside.chars().all(plain) {
                self.list(self.read_type(inside))
            } else {
                Ty::Unknown
            };
        }
        match of {
            "()" | "nil" => return Ty::Nil,
            "string" => return Ty::Text(None),
            "number" | "int" | "int64" | "float" | "double" | "boolean" | "bool" => {
                return Ty::Plain;
            }
            "Instances" => return self.list(self.read_type("Instance")),
            _ => {}
        }
        let (kind, name) = match of.split_once('.') {
            Some(("Datatype", name)) => (Some("datatype"), name),
            Some(("Enum", name)) => (Some("enum"), name),
            Some(("Class", name)) => (Some("class"), name),
            Some(_) => return Ty::Unknown,
            None => (None, of),
        };
        let mut found = self.names.types(kind, name);
        // What makes objects has the name of their class.
        if found.iter().any(|at| self.kind(*at) == "class") {
            found.retain(|at| self.kind(*at) != "datatype");
        }
        let [one] = found.as_slice() else {
            return Ty::Unknown;
        };
        match self.kind(*one) {
            "class" => Ty::Object {
                class: *one,
                exact: false,
            },
            // One enum, or all of them: not said which.
            "datatype" if ["Enum", "Enums"].contains(&name) => Ty::Unknown,
            "datatype" => self.value(*one),
            "enum" => Ty::Item,
            _ => Ty::Unknown,
        }
    }

    /// A list that Roblox gives.
    fn list(&self, of: Ty) -> Ty {
        Ty::List {
            of: Box::new(of),
            given: true,
        }
    }

    fn kind(&self, at: At) -> &'a str {
        &self.names.get(at).kind
    }

    /// A field of the engine data, where there is one.
    fn field(&mut self, at: At, field: &'static str) -> Result<Option<serde_json::Value>> {
        if let Some(known) = self.fields.get(&(at, field)) {
            return Ok(known.clone());
        }
        let value = engine_data(self.snapshot, self.names, at, field)?;
        self.fields.insert((at, field), value.clone());
        Ok(value)
    }

    /// What reading this entry of the reference gives.
    fn gives(&mut self, at: At) -> Result<Ty> {
        Ok(match self.kind(at) {
            "event" => Ty::Event(Some(at)),
            "property" | "constant" => match self.field(at, "type")? {
                Some(serde_json::Value::String(of)) => self.written_type(&of),
                _ => Ty::Unknown,
            },
            "method" | "function" | "constructor" => Ty::Function(at),
            "enum_item" => Ty::Item,
            _ => Ty::Unknown,
        })
    }

    /// What calling this entry of the reference gives.
    fn returns(&mut self, at: At) -> Result<Ty> {
        if self.kind(at) == "constructor" {
            return Ok(self.value(self.names.get(at).owner));
        }
        let returns = self.field(at, "returns")?;
        let of = returns
            .as_ref()
            .and_then(|all| all.get(0)?.get("type")?.as_str());
        Ok(of.map_or(Ty::Unknown, |of| self.written_type(of)))
    }

    fn binary(&mut self, operator: Operator, left: NodeId, right: NodeId) -> Result<Ty> {
        let (left, right) = (self.types[left].clone(), self.types[right].clone());
        Ok(match operator {
            // Where it goes on with the left one, that is `nil` or `false`.
            Operator::And => right,
            Operator::Or => self.one_of(vec![left, right]),
            Operator::Compare => Ty::Plain,
            Operator::Join => Ty::Text(None),
            Operator::Math(sign) => {
                let name = |of: &Ty| match of {
                    Ty::Value(at) => Some(&*self.names.get(*at).name),
                    Ty::Plain => Some("number"),
                    _ => None,
                };
                let (Some(a), Some(b)) = (name(&left), name(&right)) else {
                    return Ok(Ty::Unknown);
                };
                if (a, b) == ("number", "number") {
                    return Ok(Ty::Plain);
                }
                // The reference writes a number after the other value, but `2 * v` works too.
                let (on, other) = if a == "number" { (b, a) } else { (a, b) };
                if a == "number" && sign != "*" {
                    return Ok(Ty::Unknown);
                }
                let types = self.names.types(Some("datatype"), on);
                let all = types.iter().flat_map(|at| self.names.members(*at));
                let mut fitting = all.copied().filter(|at| {
                    self.names.short(*at) == sign
                        && self.names.operands_of(*at) == Some((on, other))
                });
                match fitting.next() {
                    Some(at) => match self.field(at, "return_type")? {
                        Some(serde_json::Value::String(of)) => self.written_type(&of),
                        _ => Ty::Unknown,
                    },
                    None => Ty::Unknown,
                }
            }
        })
    }

    // Judging.

    /// Which expressions are only what they are because of a type that can be untrue in code that
    /// works: a cast that the text doesn't bear out, because Luau takes the script's word for it, and
    /// the type of a variable that gets such a value or one that the type can't be true of, such as
    /// `local mock: Widget = {}`. Any other written type counts, also one that says more than the text
    /// shows. And nothing rests on a type inside an `IsA` for that class.
    fn rest_on_written_types(&mut self) -> Result<Vec<bool>> {
        let script = self.script;
        // Variables come after the expressions, and after those the lists that variables share.
        let of_var = |var: VarId| script.nodes.len() + var;
        let of_list = |var: VarId| of_var(script.vars.len()) + var;
        let mut resting = Vec::new();
        // What the second one is rests on what the first one is.
        let mut links: Vec<(usize, usize)> = Vec::new();
        for (id, node) in script.nodes.iter().enumerate() {
            match &node.kind {
                Kind::Local {
                    var,
                    fact,
                    elsewhere,
                } => {
                    let classes = self.classes_by_is_a(*var, *fact, *elsewhere);
                    if !self.is_shown(&self.types[id], &classes) {
                        links.push((of_var(*var), id));
                    }
                }
                Kind::Member { on, .. } | Kind::Element { on, .. } => links.push((*on, id)),
                Kind::Call { callee, .. } => links.push((*callee, id)),
                Kind::Binary {
                    operator,
                    left,
                    right,
                } => match operator {
                    Operator::And => links.push((*right, id)),
                    Operator::Or | Operator::Math(_) => links.extend([(*left, id), (*right, id)]),
                    Operator::Join | Operator::Compare => {}
                },
                Kind::Minus(of) => links.push((*of, id)),
                Kind::OneOf(all) => links.extend(all.iter().map(|one| (*one, id))),
                Kind::Table(values) => {
                    links.extend(without_names(values).map(|value| (value, id)));
                }
                Kind::Cast(value, _) => {
                    if self.bears_out(*value, &self.types[id]) {
                        links.push((*value, id));
                    } else {
                        resting.push(id);
                    }
                }
                Kind::Nil | Kind::Plain | Kind::Text(_) | Kind::Global | Kind::Unknown => {}
            }
        }
        let any_type = script.vars.iter().any(|var| var.annotation.is_some());
        let puts = if any_type { self.puts() } else { Vec::new() };
        let mut places = MOST_PLACES;
        for (var, variable) in script.vars.iter().enumerate() {
            let written = match &variable.annotation {
                Some(of) => Some(self.script_type(of)?),
                None => None,
            };
            links.push((of_list(self.same[var]), of_var(var)));
            for def in &variable.defs {
                let from = match def {
                    Def::Value(id) | Def::Index(id) | Def::Item(id) => *id,
                    // A parameter's type counts, whatever the event gives.
                    Def::Event(id, _) | Def::Itself(id) if written.is_none() => *id,
                    Def::Event(..) | Def::Itself(_) | Def::Nil | Def::Unknown => continue,
                };
                links.push((from, of_var(var)));
                // What gets into a list of lists by another name is in that one too.
                let is_part = matches!(script.nodes[from].kind, Kind::Element { .. });
                if (is_part || matches!(def, Def::Item(_)))
                    && let Some(list) = self.list_behind(from)
                {
                    links.push((of_list(self.same[var]), of_list(list)));
                }
                if let Some(written) = &written
                    && self.contradicts(def, written, &puts, &mut places)
                {
                    resting.push(of_var(var));
                }
            }
        }
        let fitting = self.fitting.iter();
        links.extend(fitting.map(|(var, value)| (*value, of_list(*var))));
        links.sort_unstable();
        let mut on_trust = vec![false; of_list(script.vars.len())];
        while let Some(at) = resting.pop() {
            if std::mem::replace(&mut on_trust[at], true) {
                continue;
            }
            let first = links.partition_point(|(from, _)| *from < at);
            let from_here = links[first..].iter().take_while(|(from, _)| *from == at);
            resting.extend(from_here.map(|(_, to)| *to));
        }
        on_trust.truncate(script.nodes.len());
        Ok(on_trust)
    }

    /// Whether one of the `IsA`s around it says that it is `of`.
    fn is_shown(&self, of: &Ty, classes: &[&str]) -> bool {
        let Ty::Object { class, .. } = of else {
            return false;
        };
        (classes.iter()).any(|name| self.names.types(Some("class"), name).first() == Some(class))
    }

    /// Whether the text shows that `written` is true of this expression.
    fn bears_out(&self, id: NodeId, written: &Ty) -> bool {
        match (&self.script.nodes[id].kind, written) {
            (Kind::Table(values), Ty::List { of, .. }) => {
                without_names(values).all(|value| self.bears_out(value, of))
            }
            // `nil :: any` is only a place for what comes later.
            _ => self.types[id] == Ty::Nil || self.is_a(&self.types[id], written),
        }
    }

    /// Whether everything that is `value` is `written` too.
    fn is_a(&self, value: &Ty, written: &Ty) -> bool {
        match (value, written) {
            (Ty::List { of: value, .. }, Ty::List { of: written, .. }) => self.is_a(value, written),
            (Ty::Child(class), written) => {
                let value = Ty::Object {
                    class: *class,
                    exact: false,
                };
                self.fits(&value, written)
            }
            _ => {
                let datatype = self.datatype_of(value);
                self.fits(value, written)
                    || datatype.is_some() && datatype == self.datatype_of(written)
            }
        }
    }

    /// The datatype that the reference has for values like this one.
    fn datatype_of(&self, of: &Ty) -> Option<At> {
        match of {
            Ty::Value(at) | Ty::Shared(at) => Some(*at),
            Ty::Enums => self.datatype("Enums"),
            Ty::Enum(_) => self.datatype("Enum"),
            Ty::Item => self.datatype("EnumItem"),
            Ty::Event(_) => self.datatype("RBXScriptSignal"),
            _ => None,
        }
    }

    /// Everything that the text puts into a table or a list, in order.
    fn puts(&self) -> Vec<Put<'a>> {
        let mut puts = Vec::new();
        let mut put = |into: NodeId, keys: &[Key<'a>], what: What| {
            if let Some((var, before)) = self.place_of(into) {
                let place = What::In(var);
                let keys = [&before, keys].concat();
                puts.push(Put { place, keys, what });
            }
        };
        for (id, value) in &self.script.written {
            put(*id, &[], What::Node(*value));
        }
        for (var, variable) in self.script.vars.iter().enumerate() {
            for def in &variable.defs {
                // What gets into `row` is in `grid[1]` too after `local row = grid[1]`.
                match def {
                    Def::Value(id) => put(*id, &[], What::In(self.same[var])),
                    Def::Item(id) => put(*id, &[Key::Any], What::In(self.same[var])),
                    _ => {}
                }
            }
        }
        for node in &self.script.nodes {
            if let Kind::Call { callee, args } = &node.kind
                && let Ty::Function(function) = self.types[*callee]
            {
                match (&*self.names.ask(function), args.as_slice()) {
                    ("table.insert", [list, .., value]) => {
                        put(*list, &[Key::Any], What::Node(*value));
                    }
                    ("rawset", [list, key, value]) => {
                        put(*list, &[self.key(*key)], What::Node(*value));
                    }
                    ("table.move", [from, ..]) => {
                        put(*args.get(4).unwrap_or(from), &[], What::Node(*from));
                    }
                    _ => {}
                }
            }
        }
        for (id, node) in self.script.nodes.iter().enumerate() {
            if let Kind::Table(values) = &node.kind {
                puts.extend(values.iter().map(|(key, value)| Put {
                    place: What::Node(id),
                    keys: vec![match key {
                        script::Key::Number(number) => Key::Number(*number),
                        script::Key::Name(name) => Key::Name(self.slice(name)),
                        script::Key::Of(key) => self.key(*key),
                    }],
                    what: What::Node(*value),
                }));
            }
        }
        puts.sort_unstable();
        puts
    }

    fn key(&self, id: NodeId) -> Key<'a> {
        let node = &self.script.nodes[id];
        match (&self.types[id], &node.kind) {
            (Ty::Text(Some(name)), _) => Key::Name(self.slice(name)),
            (_, Kind::Plain) => self.slice(&node.name).parse().map_or(Key::Any, Key::Number),
            _ => Key::Any,
        }
    }

    /// The variable that `id` is a part of, and by what keys: `grid[1].name`.
    fn place_of(&self, mut id: NodeId) -> Option<(VarId, Vec<Key<'a>>)> {
        let mut keys = Vec::new();
        while keys.len() <= MOST_LISTS {
            let node = &self.script.nodes[id];
            id = match &node.kind {
                Kind::Member { on, sign: '.', .. } => {
                    keys.push(Key::Name(self.slice(&node.name)));
                    *on
                }
                Kind::Element { on, key, .. } => {
                    keys.push(self.key(*key));
                    *on
                }
                Kind::Cast(value, _) => *value,
                Kind::Local { var, .. } => {
                    keys.reverse();
                    return Some((self.same[*var], keys));
                }
                _ => return None,
            };
        }
        None
    }

    /// Whether a variable with the type `written` gets something from `def` that the type can't be
    /// true of, or that only a cast says it is, as far as the text shows it: also in one branch of
    /// several, by way of another variable, or in a table. `places` is how many can still be looked at.
    fn contradicts(&self, def: &Def, written: &Ty, puts: &[Put<'a>], places: &mut usize) -> bool {
        let (id, keys) = match def {
            Def::Value(id) => (*id, Vec::new()),
            Def::Item(over) => (*over, vec![Key::Any]),
            _ => return false,
        };
        // Each with the type that what is in it by these keys must have. The last key comes first.
        let mut open = vec![(What::Node(id), written.clone(), keys)];
        let (mut seen, mut seen_vars) = (HashSet::new(), HashSet::new());
        while let Some((what, written, mut keys)) = open.pop() {
            if *places == 0 {
                return true;
            }
            *places -= 1;
            let id = match what {
                What::Node(id) => id,
                What::In(_) => {
                    if seen.insert((what, written.clone(), keys.clone())) {
                        self.look_in(what, &written, &keys, puts, places, &mut open);
                    }
                    continue;
                }
            };
            let node = &self.script.nodes[id];
            let of = keys.iter().try_fold(&self.types[id], |of, _| match of {
                Ty::List { of, .. } => Some(&**of),
                _ => None,
            });
            if of.is_some_and(|of| self.cannot_be(of, &written)) {
                return true;
            }
            match &node.kind {
                Kind::OneOf(all) => {
                    let all = all.iter();
                    open.extend(all.map(|id| (What::Node(*id), written.clone(), keys.clone())));
                }
                Kind::Binary {
                    operator: Operator::Or,
                    left,
                    right,
                } => {
                    open.push((What::Node(*left), written.clone(), keys.clone()));
                    open.push((What::Node(*right), written, keys));
                }
                Kind::Binary {
                    operator: Operator::And,
                    right,
                    ..
                } => open.push((What::Node(*right), written, keys)),
                Kind::Cast(value, _) => {
                    if !self.bears_out(*value, &self.types[id]) {
                        return true;
                    }
                }
                Kind::Table(_) => self.look_in(what, &written, &keys, puts, places, &mut open),
                Kind::Member { on, sign: '.', .. } if keys.len() < MOST_LISTS => {
                    keys.push(Key::Name(self.slice(&node.name)));
                    open.push((What::Node(*on), written, keys));
                }
                Kind::Element { on, key, .. } if keys.len() < MOST_LISTS => {
                    keys.push(self.key(*key));
                    open.push((What::Node(*on), written, keys));
                }
                Kind::Call { callee, args } => {
                    let by = &self.script.nodes[*callee];
                    let gives_a_table =
                        matches!(by.kind, Kind::Global) && self.slice(&by.name) == "setmetatable";
                    let table = Ty::Own { metatable: true };
                    if gives_a_table && keys.is_empty() && self.cannot_be(&table, &written) {
                        return true;
                    }
                    let name = match self.types[*callee] {
                        Ty::Function(at) => self.names.ask(at),
                        _ => "".into(),
                    };
                    if TAKE_OUT.contains(&&*name) && keys.len() < MOST_LISTS {
                        keys.push(Key::Any);
                    } else if !gives_a_table && !GIVE_BACK.contains(&&*name) {
                        continue;
                    }
                    if let Some(first) = args.first() {
                        open.push((What::Node(*first), written, keys));
                    }
                }
                Kind::Local {
                    var,
                    fact,
                    elsewhere,
                } => {
                    let classes = self.classes_by_is_a(*var, *fact, *elsewhere);
                    if keys.is_empty() && self.is_shown(&self.types[id], &classes) {
                        continue;
                    }
                    if !seen_vars.insert((*var, written.clone(), keys.clone())) {
                        continue;
                    }
                    let variable = &self.script.vars[*var];
                    // Also when it has a type of its own, because what is put into a table or
                    // comes out of a call goes by what it really got.
                    for def in variable.defs.iter().take(*places) {
                        let (id, more) = match def {
                            Def::Value(id) => (*id, None),
                            Def::Item(over) if keys.len() < MOST_LISTS => (*over, Some(Key::Any)),
                            _ => continue,
                        };
                        let mut keys = keys.clone();
                        keys.extend(more);
                        open.push((What::Node(id), written.clone(), keys));
                    }
                    open.push((What::In(self.same[*var]), written, keys));
                }
                _ => {}
            }
        }
        false
    }

    /// Adds what the text puts in there by these keys to what is `open`.
    fn look_in(
        &self,
        place: What,
        written: &Ty,
        keys: &[Key<'a>],
        puts: &[Put<'a>],
        places: &mut usize,
        open: &mut Vec<(What, Ty, Vec<Key<'a>>)>,
    ) {
        let first = match (keys.last(), written) {
            (Some(key), _) => Some(*key),
            (None, Ty::List { .. }) => Some(Key::Any),
            (None, _) => None,
        };
        let from = |key: Option<Key>| {
            let is_before = |put: &Put| (put.place, put.keys.first().copied()) < (place, key);
            let begin = puts.partition_point(is_before);
            puts[begin..]
                .iter()
                .take_while(move |put| put.place == place)
        };
        // Those by an unknown key, and before them the ones that have all that another table has.
        let by_any = from(None).take_while(|put| {
            first == Some(Key::Any) || put.keys.first().is_none_or(|key| *key == Key::Any)
        });
        let by_this = from(first).take_while(|put| {
            first.is_some_and(|key| key != Key::Any) && put.keys.first() == first.as_ref()
        });
        for put in by_any.chain(by_this) {
            if *places == 0 {
                return;
            }
            *places -= 1;
            let (mut written, mut keys) = (written, keys.to_vec());
            let fits = put.keys.iter().all(|key| {
                let asked = match (keys.pop(), written) {
                    (Some(asked), _) => asked,
                    (None, Ty::List { of, .. }) => {
                        written = of;
                        Key::Any
                    }
                    (None, _) => return false,
                };
                asked == Key::Any || *key == Key::Any || asked == *key
            });
            if fits {
                open.push((put.what, written.clone(), keys));
            }
        }
    }

    /// Whether nothing that is `value` can be `written`.
    fn cannot_be(&self, value: &Ty, written: &Ty) -> bool {
        match (value, written) {
            // Nothing is said of what is plain, whatever it is.
            (Ty::Unknown, _) | (_, Ty::Unknown | Ty::Nil | Ty::Plain) => false,
            (Ty::Own { .. }, Ty::List { .. } | Ty::Own { .. }) | (Ty::Text(_), Ty::Text(_)) => {
                false
            }
            (Ty::List { of: value, .. }, Ty::List { of: written, .. }) => {
                self.cannot_be(value, written)
            }
            (Ty::Object { class, .. } | Ty::Child(class), Ty::Object { class: written, .. }) => {
                let exact = matches!(value, Ty::Object { exact: true, .. });
                class != written
                    && !self.above(*class).contains(written)
                    && (exact || !self.above(*written).contains(class))
            }
            _ => !self.is_a(value, written),
        }
    }

    fn right(&mut self) {
        if self.reports {
            self.judged.judged += 1;
        }
    }

    /// Reports something about the expression `id`, whose name or text is at `at`.
    fn report(&mut self, id: NodeId, reason: Reason, about: About, at: usize) {
        if !self.reports {
            return;
        }
        let node = &self.script.nodes[id];
        let end = self.closed(id).max(at);
        let why = reason;
        let reason = match why.verdict() {
            Verdict::Mistake if self.on_trust[id] => Reason::WrittenType,
            _ => why,
        };
        let found = Found {
            reason,
            why,
            about,
            at,
            written: node.start.min(at)..end,
        };
        if reason.is_unsure() {
            self.judged.unsure += 1;
            // `a.b.c`, where nobody knows what `a.b` is: one finding is enough for both.
            if let Kind::Member { on, .. } | Kind::Element { on, .. } = node.kind
                && let Some(before) = self.found.get(&self.behind(on))
                && before.reason.is_unsure()
                && !before.reason.knows_the_name()
                && !reason.knows_the_name()
            {
                let covered = self.behind(on);
                let before = self.found.remove(&covered).expect("it was there just now");
                self.covered.insert(covered, before.clone());
                let both = Found {
                    // What came first is why nobody knows what comes after.
                    reason: before.reason,
                    why: before.why,
                    about: before.about,
                    ..found
                };
                self.found.insert(id, both);
                return;
            }
        } else {
            self.judged.judged += 1;
        }
        self.found.insert(id, found);
    }

    /// Where an expression ends, with the bracket after its key.
    fn closed(&self, id: NodeId) -> usize {
        let node = &self.script.nodes[id];
        let end = node.name.end;
        let closes = matches!(node.kind, Kind::Element { .. }) && self.text[end..].starts_with(']');
        end + usize::from(closes)
    }

    /// What `id` gets its value from: for a call, the function.
    fn behind(&self, id: NodeId) -> NodeId {
        match self.script.nodes[id].kind {
            Kind::Call { callee, .. } => callee,
            _ => id,
        }
    }

    fn unsure(&mut self, id: NodeId, reason: Reason) {
        let at = self.script.nodes[id].name.start;
        self.report(id, reason, About::Itself, at);
    }

    /// Reports a use of something that is in the reference: it is right, not allowed here, or
    /// outdated.
    fn in_reference(&mut self, id: NodeId, at_text: usize, hits: &[At], usage: Use) -> Result<()> {
        if !self.reports {
            return Ok(());
        }
        let sets = usage == Use::Set;
        // Where a name is several things, the one with the least against it counts.
        let mut against: Option<(At, Reason)> = None;
        for hit in hits {
            let Some(reason) = self.against(*hit, sets)? else {
                against = None;
                break;
            };
            if against.is_none_or(|(_, worse)| worse.verdict() < reason.verdict()) {
                against = Some((*hit, reason));
            }
        }
        let not_allowed = |judge: &mut Self, (of, reason)| {
            judge.report(id, reason, About::Use { of, sets }, at_text);
        };
        if let Some(found) = against
            && found.1.verdict() == Verdict::Mistake
        {
            not_allowed(self, found);
            return Ok(());
        }
        // Seen in Studio: a property that is closed to a script can't be read by its old name either.
        // So both spellings get the same finding then.
        let is_closed = matches!(against, Some((of, Reason::MaybeNotAllowed))
            if self.kind(of) == "property");
        let by_old_name = !is_closed && self.by_old_name.contains(&id);
        let mut outdated = !hits.is_empty();
        for hit in hits {
            outdated &= by_old_name || self.is_deprecated(*hit)?;
        }
        if outdated {
            let about = match against {
                Some((of, Reason::MaybeNotAllowed)) => About::Use { of, sets },
                _ => About::Entry(hits[0]),
            };
            let reason = match by_old_name {
                true => Reason::OldName,
                false => Reason::Deprecated,
            };
            self.report(id, reason, about, at_text);
        } else if let Some(found) = against {
            not_allowed(self, found);
        } else {
            self.right();
        }
        Ok(())
    }

    /// What stands against using `at` in this kind of script, or against setting it.
    fn against(&mut self, at: At, sets: bool) -> Result<Option<Reason>> {
        if let Some(known) = self.against.get(&(at, sets)) {
            return Ok(*known);
        }
        let against = access::against(self.snapshot, self.names, at, sets, self.script_kind)?;
        let reason = against.map(|against| against.reason);
        self.against.insert((at, sets), reason);
        Ok(reason)
    }

    /// The one of `all` with the least against it, when none of them is for every script.
    fn closed_on_all(
        &mut self,
        all: &[At],
        sets: bool,
        counts: fn(Reason) -> bool,
    ) -> Result<Option<At>> {
        if !self.reports {
            return Ok(None);
        }
        let mut least: Option<(At, Verdict)> = None;
        for at in all {
            let Some(reason) = self.against(*at, sets)?.filter(|reason| counts(*reason)) else {
                return Ok(None);
            };
            if least.is_none_or(|(_, verdict)| verdict < reason.verdict()) {
                least = Some((*at, reason.verdict()));
            }
        }
        Ok(least.map(|(at, _)| at))
    }

    fn is_missing(
        &mut self,
        id: NodeId,
        at_text: usize,
        name: &str,
        on: Option<At>,
        asked: String,
    ) {
        if !self.reports {
            return;
        }
        let asked = begins(&asked).to_string();
        let reason = self.missing(name);
        self.report(id, reason, About::Missing { on, asked }, at_text);
    }

    /// Whether a name that isn't where it was looked for is somewhere else. Nothing else decides
    /// between these two, so that neither is ever said without having looked.
    fn missing(&self, name: &str) -> Reason {
        if self.names.called(name).is_empty() {
            Reason::MadeUp
        } else {
            Reason::Misplaced
        }
    }

    /// The names that the reference uses in what it says of something else. It has no entry for some of
    /// those, and then nobody can say what they are.
    fn mentioned(&mut self) -> Result<&Mentioned> {
        if self.mentioned.is_none() {
            self.mentioned = Some(mentioned(self.snapshot)?);
        }
        Ok(self.mentioned.get_or_insert_default())
    }

    /// Whether it uses an enum of this name, and has no page of this name.
    fn is_mentioned_enum(&mut self, name: &str) -> Result<bool> {
        let has_page = !self.names.types(None, name).is_empty();
        Ok(!has_page && self.mentioned()?.enums.contains(name))
    }

    fn global(&mut self, id: NodeId, name: &'a str) -> Result<Ty> {
        if self.script.own_globals.contains(name) {
            return Ok(Ty::Unknown);
        }
        // `getfenv().wait = …` sets a global too, and an environment can have any other `game`. A
        // function with Roblox's name is still taken for Roblox's: that is no ground for a mistake.
        if self.own_environment && self.script.own_fields.contains(name) {
            return Ok(Ty::Unknown);
        }
        if self.own_environment
            && !(self.names.called(name).into_iter()).any(|at| self.is_a_global_function(at))
        {
            return Ok(Ty::Unknown);
        }
        if let Some(variable) = self.names.variable(name) {
            if name == "Enum" {
                return Ok(Ty::Enums);
            }
            let Some(of) = self.names.type_of_variable(variable).map(String::from) else {
                return Ok(Ty::Unknown);
            };
            // An enum or a list of globals with the name of the class doesn't come between.
            return Ok(match self.names.types(Some("class"), &of).is_empty() {
                true => self.written_type(&of),
                false => self.written_type(&format!("Class.{of}")),
            });
        }
        let table = (self.names.types(Some("datatype"), name).into_iter())
            .chain(self.names.types(Some("library"), name))
            .find(|at| self.is_a_table(*at));
        if let Some(table) = table {
            return Ok(Ty::Table(table));
        }
        let hits: Vec<At> = (self.names.called(name).into_iter())
            .filter(|at| self.is_a_global_function(*at))
            .collect();
        if let Some(&first) = hits.first() {
            let start = self.script.nodes[id].name.start;
            self.in_reference(id, start, &hits, Use::Read)?;
            return Ok(Ty::Function(first));
        }
        self.not_set(id, name);
        Ok(Ty::Unknown)
    }

    fn is_a_global_function(&self, at: At) -> bool {
        self.kind(at) == "function" && self.kind(self.names.get(at).owner) == "global"
    }

    /// Reports the undeclared global `name`, or something reached from it.
    fn not_set(&mut self, id: NodeId, name: &str) {
        let at = self.script.nodes[id].name.start;
        let about = About::Missing {
            on: None,
            asked: name.into(),
        };
        self.report(id, Reason::NotSetHere, about, at);
    }

    /// Takes back that `id` is unsure, because more is known about it now.
    fn take_back(&mut self, id: NodeId) {
        if self.found.remove(&id).is_some() {
            self.judged.unsure -= 1;
        }
    }

    /// Whether a script can reach a datatype or library by its name: it has something that
    /// doesn't need a value of it.
    fn is_a_table(&self, at: At) -> bool {
        self.kind(at) == "library"
            || (self.names.members(at).iter()).any(|at| self.is_of_a_table(*at))
    }

    /// Whether this member of a datatype is reached by the datatype's name, not on a value.
    fn is_of_a_table(&self, member: At) -> bool {
        ["constructor", "function", "constant"].contains(&self.kind(member))
    }

    /// The members called `name` on `owner` or above it.
    fn on(&mut self, owner: At, sign: char, name: &'a str) -> Vec<At> {
        let names = self.names;
        let found = self.members.entry((owner, sign, name)).or_insert_with(|| {
            let hits = names.member(owner, sign, name);
            hits.into_iter().map(|hit| hit.at).collect()
        });
        found.clone()
    }

    /// The members called `name` on `owner` or above it, or else those that Studio still takes this
    /// old name for.
    fn on_by_any_name(
        &mut self,
        id: NodeId,
        owner: At,
        sign: char,
        name: &'a str,
    ) -> Result<Vec<At>> {
        let hits = self.on(owner, sign, name);
        if !hits.is_empty() {
            return Ok(hits);
        }
        let hits = self.by_an_old_name(owner, sign, name)?;
        if !hits.is_empty() {
            self.by_old_name.insert(id);
        }
        Ok(hits)
    }

    /// The members of `owner` that Studio still takes this old name for, as far as that was tried.
    fn by_an_old_name(&mut self, owner: At, sign: char, name: &'a str) -> Result<Vec<At>> {
        if let Some(known) = self.old_members.get(&(owner, sign, name)) {
            return Ok(known.clone());
        }
        let names = self.names;
        let hits = |today: &str| -> Vec<At> {
            let hits = names.member(owner, sign, today).into_iter();
            hits.map(|hit| hit.at).collect()
        };
        let mut found = Vec::new();
        if let Some(today) = old_names::member(&names.get(owner).name, name) {
            found = hits(today);
        } else if self.kind(owner) == "class"
            && let Some(today) = old_names::with_a_big_letter(name)
        {
            for hit in hits(&today) {
                if self.may_have_an_old_name(hit)? && self.was_tried(hit)? {
                    found.push(hit);
                }
            }
        }
        self.old_members.insert((owner, sign, name), found.clone());
        Ok(found)
    }

    /// Whether scripts have this member at all. Studio takes no old name for one that they don't.
    fn may_have_an_old_name(&mut self, member: At) -> Result<bool> {
        Ok(!self.has_tag(member, access::NOT_SCRIPTABLE)?)
    }

    /// Whether the old name of this member was tried in Studio. A callback can only be set, and what
    /// only some scripts may read wasn't looked at.
    fn was_tried(&mut self, member: At) -> Result<bool> {
        let class = &self.names.get(self.names.get(member).owner).name;
        Ok(old_names::were_tried(class)
            && self.kind(member) != "callback"
            && access::is_open_to_read(self.snapshot, self.names, member)?)
    }

    /// Reports a name that a class doesn't have. If only its first letter is small, it can be an old
    /// name that nobody has tried, or of a class below this one.
    fn is_missing_on_class(
        &mut self,
        id: NodeId,
        class: At,
        exact: bool,
        (sign, name, usage): (char, &str, Use),
    ) -> Result<()> {
        if !self.reports {
            return Ok(());
        }
        let at_text = self.script.nodes[id].name.start;
        let owner = &self.names.get(class).name;
        if let Some(today) = old_names::with_a_big_letter(name) {
            let above = self.above(class);
            let mut fitting = Vec::new();
            for at in self.names.called(&today) {
                let of = self.names.get(at).owner;
                let is_of_it = of == class || above.contains(&of);
                let is_below = !exact && self.above(of).contains(&class);
                let fits = sign == '.' || self.names.sign(at) == Some(':');
                if (is_of_it || is_below) && fits && self.may_have_an_old_name(at)? {
                    fitting.push(at);
                }
            }
            if !fitting.is_empty() {
                let asked = format!("Class.{owner}{sign}{today}");
                let sets = usage == Use::Set;
                let counts =
                    |reason: Reason| reason.closes() || reason.verdict() == Verdict::Mistake;
                let about = match self.closed_on_all(&fitting, sets, counts)? {
                    Some(of) => About::OldName {
                        class,
                        asked,
                        of,
                        sets,
                    },
                    None => About::Missing {
                        on: Some(class),
                        asked,
                    },
                };
                self.report(id, Reason::MaybeOldName, about, at_text);
                return Ok(());
            }
        }
        let asked = format!("Class.{owner}{sign}{name}");
        self.is_missing(id, at_text, name, Some(class), asked);
        Ok(())
    }

    fn member(
        &mut self,
        id: NodeId,
        on: NodeId,
        sign: char,
        name: &'a str,
        usage: Use,
    ) -> Result<Ty> {
        let at_text = self.script.nodes[id].name.start;
        // No name is that long, and a text used as one can be as long as the script.
        let name = begins(name);
        match self.types[on].clone() {
            Ty::Object { class, exact } => {
                self.on_object(id, on, class, exact, (sign, name, usage))
            }
            Ty::Child(class) => self.on_object(id, on, class, false, (sign, name, usage)),
            Ty::Value(datatype) | Ty::Table(datatype) => {
                let hits = self.on_by_any_name(id, datatype, sign, name)?;
                if hits.is_empty() {
                    if matches!(self.types[on], Ty::Value(_))
                        && self.works_without_entry(id, datatype, (sign, name, usage))
                    {
                        return Ok(Ty::Unknown);
                    }
                    let word = if self.kind(datatype) == "library" {
                        "Library"
                    } else {
                        "Datatype"
                    };
                    let owner = &self.names.get(datatype).name;
                    let asked = format!("{word}.{owner}{sign}{name}");
                    self.is_missing(id, at_text, name, Some(datatype), asked);
                    return Ok(Ty::Unknown);
                }
                // `Span.Length`, where only a span has a length, or `span.new`. A function called
                // with `:` on a value is told below.
                let is_table = matches!(self.types[on], Ty::Table(_));
                let of_values = !(hits.iter()).any(|at| self.is_of_a_table(*at));
                if self.kind(datatype) == "datatype"
                    && is_table == of_values
                    && (is_table || sign == '.')
                {
                    self.report(id, Reason::TypeOrValue, About::Entry(hits[0]), at_text);
                    return Ok(Ty::Unknown);
                }
                self.is_there(id, sign, usage, hits)
            }
            Ty::Event(_) => match self.datatype("RBXScriptSignal") {
                Some(signal) => {
                    let hits = self.on_by_any_name(id, signal, sign, name)?;
                    if hits.is_empty() {
                        let asked = format!("Datatype.RBXScriptSignal{sign}{name}");
                        self.is_missing(id, at_text, name, Some(signal), asked);
                        return Ok(Ty::Unknown);
                    }
                    self.is_there(id, sign, usage, hits)
                }
                None => {
                    self.unsure(id, Reason::UnknownType);
                    Ok(Ty::Unknown)
                }
            },
            Ty::Text(_) if sign == ':' => {
                let library = self.names.types(Some("library"), "string");
                let Some(&library) = library.first() else {
                    self.unsure(id, Reason::UnknownType);
                    return Ok(Ty::Unknown);
                };
                let hits = self.on(library, '.', name);
                if hits.is_empty() {
                    let asked = format!("Library.string.{name}");
                    self.is_missing(id, at_text, name, Some(library), asked);
                    return Ok(Ty::Unknown);
                }
                self.in_reference(id, at_text, &hits, usage)?;
                Ok(Ty::Function(hits[0]))
            }
            Ty::Enums => {
                if let Some(&of) = self.names.types(Some("enum"), name).first() {
                    self.in_reference(id, at_text, &[of], usage)?;
                    return Ok(Ty::Enum(of));
                }
                if sign == '.' && self.reports && self.is_mentioned_enum(name)? {
                    self.unsure(id, Reason::OnlyMentioned);
                    return Ok(Ty::Unknown);
                }
                self.on_datatype_or(
                    id,
                    "Enums",
                    (sign, name, usage),
                    (None, format!("Enum.{name}")),
                )
            }
            Ty::Enum(of) => {
                let names = self.names;
                let called = |name: &str| -> Vec<At> {
                    let items = names.members(of).iter().copied();
                    items.filter(|at| names.short(*at) == name).collect()
                };
                let of_enum = &names.get(of).name;
                let mut items = called(name);
                if items.is_empty()
                    && let Some(today) = old_names::item(of_enum, name)
                {
                    items = called(today);
                    self.by_old_name.insert(id);
                }
                if sign == '.' && !items.is_empty() {
                    self.in_reference(id, at_text, &items, usage)?;
                    return Ok(Ty::Item);
                }
                let item = format!("{of_enum}.{name}");
                let is_an_item = old_names::is_an_item_without_entry(of_enum, name)
                    || self.reports && self.mentioned()?.enums.contains(&item);
                if sign == '.' && is_an_item {
                    self.unsure(id, Reason::OnlyMentioned);
                    return Ok(Ty::Item);
                }
                let asked = format!("Enum.{item}");
                self.on_datatype_or(id, "Enum", (sign, name, usage), (Some(of), asked))
            }
            Ty::Item => {
                let item = self.datatype("EnumItem");
                if let Some(item) = item
                    && self.works_without_entry(id, item, (sign, name, usage))
                {
                    return Ok(Ty::Unknown);
                }
                let asked = format!("Datatype.EnumItem{sign}{name}");
                self.on_datatype_or(id, "EnumItem", (sign, name, usage), (item, asked))
            }
            // `shared:clone()`, where the reference has `SharedTable.clone(shared)`.
            Ty::Shared(datatype) if sign == ':' => match self.on(datatype, sign, name) {
                hits if hits.is_empty() => {
                    self.unsure(id, Reason::UnknownType);
                    Ok(Ty::Unknown)
                }
                hits => self.is_there(id, sign, usage, hits),
            },
            Ty::Shared(_) => Ok(Ty::Unknown),
            // The script's own table: nothing of Roblox's.
            Ty::Own { metatable: false } => Ok(Ty::Unknown),
            Ty::List { given: true, .. } => {
                // In a list that the script keeps, a name can be what the script put in.
                let is_kept = !matches!(self.script.nodes[on].kind, Kind::Call { .. });
                if self.can_have_names(on) || is_kept && self.script.own_fields.contains(name) {
                    self.unsure(id, Reason::UnknownType);
                } else {
                    self.report(id, Reason::OnAList, About::Itself, at_text);
                }
                Ok(Ty::Unknown)
            }
            Ty::Own { metatable: true } if self.script.own_fields.contains(name) => Ok(Ty::Unknown),
            _ => self.on_unknown(id, on, name),
        }
    }

    /// Whether something else than numbers can be a key of this list.
    fn can_have_names(&self, list: NodeId) -> bool {
        match self.script.nodes[list].kind {
            Kind::Call { .. } => false,
            Kind::Local { var, .. } => {
                let var = self.same[var];
                let writes = &self.known_writes;
                self.lists_unsure || writes.given_away.contains(&var) || writes.keyed.contains(&var)
            }
            _ => true,
        }
    }

    fn datatype(&self, name: &str) -> Option<At> {
        self.names.types(Some("datatype"), name).first().copied()
    }

    /// A member of a datatype that the reference may not have; then the name is missing.
    fn on_datatype_or(
        &mut self,
        id: NodeId,
        datatype: &str,
        (sign, name, usage): (char, &'a str, Use),
        (on, asked): (Option<At>, String),
    ) -> Result<Ty> {
        let hits = (self.datatype(datatype)).map_or(Vec::new(), |at| self.on(at, sign, name));
        if hits.is_empty() {
            let at_text = self.script.nodes[id].name.start;
            self.is_missing(id, at_text, name, on, asked);
            return Ok(Ty::Unknown);
        }
        self.is_there(id, sign, usage, hits)
    }

    /// A member of something nobody knows.
    fn on_unknown(&mut self, id: NodeId, on: NodeId, name: &str) -> Result<Ty> {
        if !self.reports {
            return Ok(Ty::Unknown);
        }
        // `Enum.Finsh.Matte`: the first name is wrong, and that says it all.
        let before = self.found.get(&self.behind(on));
        if before.is_some_and(|before| before.why.verdict() == Verdict::Mistake) {
            return Ok(Ty::Unknown);
        }
        let base = &self.script.nodes[on];
        let undeclared = matches!(base.kind, Kind::Global)
            && !self.own_environment
            && !self.script.own_globals.contains(self.slice(&base.name));
        // `_G` and `shared` are in the reference; what is in them isn't.
        if undeclared && self.names.variable(self.slice(&base.name)).is_none() {
            let written = self.slice(&base.name);
            let class = self.names.types(Some("class"), written);
            if let (Some(_), "new") = (class.first(), name) {
                self.take_back(on);
                let asked = format!("{written}.new");
                let at = base.name.start;
                let on = class.first().copied();
                self.report(id, self.missing(name), About::Missing { on, asked }, at);
                return Ok(Ty::Unknown);
            }
            // `Vectr.new`: nothing sets it, and one letter further there is a table that has this.
            let tables = self.tables.iter();
            let tables = tables.map(|at| (&*self.names.get(*at).name, *at));
            let close = near::closest(written, tables);
            let has = |at: At| {
                self.names
                    .members(at)
                    .iter()
                    .any(|at| self.names.short(*at) == name)
            };
            if class.is_empty() && close.iter().any(|(_, at)| has(*at)) {
                self.take_back(on);
                let at = base.name.start;
                let about = About::Missing {
                    on: None,
                    asked: written.into(),
                };
                self.report(on, self.missing(written), about, at);
                return Ok(Ty::Unknown);
            }
            self.not_set(id, written);
            return Ok(Ty::Unknown);
        }
        self.unsure(id, Reason::UnknownType);
        Ok(Ty::Unknown)
    }

    fn on_object(
        &mut self,
        id: NodeId,
        on: NodeId,
        class: At,
        exact: bool,
        (sign, name, usage): (char, &'a str, Use),
    ) -> Result<Ty> {
        let at_text = self.script.nodes[id].name.start;
        let hits = self.on(class, sign, name);
        if !hits.is_empty() {
            return self.is_on_object(id, (class, exact), (sign, usage), hits);
        }
        if sign == '.'
            && usage == Use::Read
            && let Some(service) = self.names.service_of(class, name)
        {
            self.in_reference(id, at_text, &[service], usage)?;
            return Ok(Ty::Object {
                class: service,
                exact: true,
            });
        }
        if !self.names.has_engine_data() || self.names.lacks_a_parent(class) {
            let about = About::Type {
                of: class,
                member: name.into(),
            };
            self.report(id, Reason::InheritanceUnknown, about, at_text);
            return Ok(Ty::Unknown);
        }
        let hits = self.by_an_old_name(class, sign, name)?;
        if !hits.is_empty() {
            self.by_old_name.insert(id);
            return self.is_on_object(id, (class, exact), (sign, usage), hits);
        }
        if self.works_without_entry(id, class, (sign, name, usage)) {
            return Ok(Ty::Unknown);
        }
        let asked = format!("Class.{}{sign}{name}", self.names.get(class).name);
        let below = |at: &At| {
            let owner = self.names.get(*at).owner;
            owner != *at && self.above(owner).contains(&class)
        };
        let mut all_below = match exact {
            true => Vec::new(),
            false => self.names.called(name),
        };
        all_below.retain(below);
        // An object can have a child with any name, and that is what the name gives then.
        // Everything from the class with this method on can be one.
        let has_children = |at: &At| self.names.has(*at, "FindFirstChild");
        let above = self.above(class);
        let mut line = std::iter::once(class).chain(above.iter().copied());
        let mut child = line.rfind(has_children).or_else(|| {
            // This class has none, but one below it can.
            let owners = self.names.called("FindFirstChild").into_iter();
            let mut owners = owners.map(|at| self.names.get(at).owner);
            owners.find(|at| !exact && self.above(*at).contains(&class))
        });
        // But no child can be set or called.
        child = child.filter(|_| sign == '.' && usage == Use::Read);
        if !all_below.is_empty() {
            let sets = usage == Use::Set;
            let on = Some(class);
            let about = match self.closed_on_all(&all_below, sets, Reason::closes)? {
                Some(of) => About::ClosedBelow {
                    class,
                    asked,
                    of,
                    sets,
                    maybe_child: child.is_some(),
                },
                None => About::Missing { on, asked },
            };
            self.report(id, Reason::MaybeSubclass, about, at_text);
            return Ok(Ty::Unknown);
        }
        if let Some(child) = child {
            let on = Some(class);
            self.report(
                id,
                Reason::MaybeChild,
                About::Missing { on, asked },
                at_text,
            );
            return Ok(Ty::Child(child));
        }
        // `part.Tuched:Connect(…)`: a child has no `Connect`, so `Tuched` was meant as an event.
        if matches!(self.types[on], Ty::Child(_))
            && let Kind::Member { on: owner, .. } = self.script.nodes[on].kind
            && let Some(signal) = self.datatype("RBXScriptSignal")
            && let hits = self.on_by_any_name(id, signal, sign, name)?
            && !hits.is_empty()
        {
            if self.reports {
                self.judged.unsure -= 1;
                let event = self.slice(&self.script.nodes[on].name);
                let (class, exact) = match self.types[owner] {
                    Ty::Object { class, exact } => (class, exact),
                    _ => (class, false),
                };
                // Nothing covers what is before it any more.
                let before = self.behind(owner);
                if let Some(covered) = self.covered.remove(&before) {
                    self.found.insert(before, covered);
                }
                self.is_missing_on_class(on, class, exact, ('.', event, Use::Read))?;
                self.in_reference(id, at_text, &hits, usage)?;
            }
            return Ok(Ty::Unknown);
        }
        // `character:WaitForChild("Humanoid"):SetClickToWalkEnabled(false)`
        let has_no_entry = usage != Use::Set
            && !exact
            && old_names::have_without_entry(name).any(|below| {
                let below = self.names.types(Some("class"), below);
                below.iter().any(|at| self.above(*at).contains(&class))
            });
        if has_no_entry {
            self.unsure(id, Reason::OnlyMentioned);
            return Ok(Ty::Unknown);
        }
        self.is_missing_on_class(id, class, exact, (sign, name, usage))?;
        Ok(Ty::Unknown)
    }

    /// Whether a class below `class` has this event too and gives something else with it, as each
    /// kind of value does with `Changed`.
    fn differs_below(&mut self, class: At, event: At) -> Result<bool> {
        if let Some(known) = self.differing.get(&(class, event)) {
            return Ok(*known);
        }
        let given = self.field(event, "parameters")?;
        let mut differs = false;
        for at in self.names.called(self.names.short(event)) {
            let owner = self.names.get(at).owner;
            if self.kind(at) == "event" && self.above(owner).contains(&class) {
                differs |= self.field(at, "parameters")? != given;
            }
        }
        self.differing.insert((class, event), differs);
        Ok(differs)
    }

    /// Whether this is a method that works in Studio though the reference has no entry for it.
    fn works_without_entry(
        &mut self,
        id: NodeId,
        owner: At,
        (sign, name, usage): (char, &str, Use),
    ) -> bool {
        let works =
            usage != Use::Set && old_names::works_without_entry(&self.names.get(owner).name, name);
        if works && sign == '.' && usage == Use::Called {
            // Whether that is right depends on what it is called with.
            self.without_entry.insert(id, owner);
        } else if works {
            self.right();
        }
        works
    }

    /// What members of an object give, which can be of a class below `class` if it isn't `exact`.
    fn is_on_object(
        &mut self,
        id: NodeId,
        (class, exact): (At, bool),
        (sign, usage): (char, Use),
        hits: Vec<At>,
    ) -> Result<Ty> {
        Ok(match self.is_there(id, sign, usage, hits)? {
            Ty::Event(Some(event)) if !exact && self.differs_below(class, event)? => {
                Ty::Event(None)
            }
            of => of,
        })
    }

    /// A member that is there. What it gives, and whether it is used as what it is.
    fn is_there(&mut self, id: NodeId, sign: char, usage: Use, hits: Vec<At>) -> Result<Ty> {
        let at_text = self.script.nodes[id].name.start;
        // Where a name is several things, the one that fits the sign is meant.
        let is_method = |at: &&At| self.names.sign(**at) == Some(':');
        let first = match sign {
            ':' => *hits.iter().find(is_method).unwrap_or(&hits[0]),
            _ => hits[0],
        };
        if sign == ':' && self.names.sign(first) != Some(':') {
            let function = ["function", "constructor"].contains(&self.kind(first));
            let reason = if function {
                Reason::WrongSign
            } else {
                Reason::NotAMethod
            };
            self.report(id, reason, About::Entry(first), at_text);
            return self.gives(first);
        }
        // Whether `.` is right for a method depends on what it is called with.
        if sign == '.' && usage == Use::Called && self.names.sign(first) == Some(':') {
            return Ok(Ty::Function(first));
        }
        self.in_reference(id, at_text, &hits, usage)?;
        // `Changed` can be an event and a property. Then nobody can say which is meant.
        let mut all = Vec::new();
        for hit in hits {
            all.push(self.gives(hit)?);
        }
        let first = all.swap_remove(0);
        let same = all.iter().all(|other| match (&first, other) {
            (Ty::Function(_), Ty::Function(_)) => true,
            (a, b) => a == b,
        });
        Ok(if same { first } else { Ty::Unknown })
    }

    fn element(&mut self, id: NodeId, on: NodeId, key: NodeId, usage: Use) -> Result<Ty> {
        let key_type = self.types[key].clone();
        let text = match &key_type {
            Ty::Text(Some(text)) => Some(self.slice(text)),
            _ => None,
        };
        match (self.types[on].clone(), text) {
            // `list["Name"]` is no way to go through a list.
            (Ty::List { .. }, Some(name)) => self.member(id, on, '.', name, usage),
            (Ty::List { of, .. }, None) => Ok(self.item(*of)),
            (Ty::Own { metatable: false } | Ty::Shared(_), _) => Ok(Ty::Unknown),
            (_, Some(name)) => self.member(id, on, '.', name, usage),
            (
                Ty::Object { .. }
                | Ty::Child(_)
                | Ty::Table(_)
                | Ty::Value(_)
                | Ty::Enums
                | Ty::Enum(_)
                | Ty::Item
                | Ty::Event(_),
                _,
            ) => {
                self.unsure(id, Reason::BuiltName);
                Ok(Ty::Unknown)
            }
            // A number or a variable is how a script goes through its own list.
            _ if matches!(key_type, Ty::Text(None)) => {
                self.unsure(id, Reason::BuiltName);
                Ok(Ty::Unknown)
            }
            _ => Ok(Ty::Unknown),
        }
    }

    /// `on[key] = …`, where `on` can be a list.
    fn sets_element(&mut self, id: NodeId, on: NodeId, key: NodeId, before: &[Ty]) {
        self.writes_into(on, self.script.written.get(&id).copied(), before);
        self.has_key(on, key);
    }

    /// Remembers that a list gets something by a key that may be a name. A name that the script itself
    /// has is known without this.
    fn has_key(&mut self, list: NodeId, key: NodeId) {
        if let Kind::Local { var, .. } = self.script.nodes[list].kind
            && self.types[key] != Ty::Plain
            && !matches!(self.script.nodes[key].kind, Kind::Text(Some(_)))
        {
            self.writes.keyed.insert(self.same[var]);
        }
    }

    fn call(&mut self, id: NodeId, callee: NodeId, args: &[NodeId], before: &[Ty]) -> Result<Ty> {
        let known = match self.types[callee] {
            Ty::Function(function) => Some(function),
            _ => None,
        };
        // `f(list)` and `pcall(f, list)` can both write into the list.
        let first = args.first().map(|first| &self.types[*first]);
        let hands_over = known.is_some_and(|at| HAND_OVER.contains(&&*self.names.ask(at)));
        if known.is_none() || hands_over || matches!(first, Some(Ty::Unknown | Ty::Plain)) {
            for arg in args {
                self.gives_away(*arg);
            }
        }
        if let Some(owner) = self.without_entry.get(&callee).copied() {
            let rests = self.reports && args.first().is_some_and(|first| self.on_trust[*first]);
            if self.is_on_itself(owner, args.first()) == Some(false) && !rests {
                let start = self.script.nodes[callee].name.start;
                self.report(callee, Reason::WrongSign, About::Itself, start);
            } else {
                self.right();
            }
        }
        let Some(function) = known else {
            return Ok(Ty::Unknown);
        };
        if WRITE_INTO.contains(&&*self.names.ask(function)) {
            for arg in args {
                self.writes_into(*arg, args.last().copied(), before);
            }
            for value in args.iter().skip(1) {
                self.gives_away(*value);
            }
            if let ("rawset", [list, key, _]) = (&*self.names.get(function).name, args)
                && let Kind::Local { var, .. } = self.script.nodes[*list].kind
                && self.types[*key] != Ty::Plain
            {
                self.writes.keyed.insert(self.same[var]);
            }
        }
        let mut args = args;
        let node = &self.script.nodes[callee];
        // Also through a name of its own: `local add = Debris.AddItem`.
        if !matches!(node.kind, Kind::Member { sign: ':', .. })
            && self.names.sign(function) == Some(':')
        {
            let start = node.name.start;
            // Without a type that can be untrue, nobody knows what the argument is.
            let rests = self.reports && args.first().is_some_and(|first| self.on_trust[*first]);
            let itself = self.is_on_itself(self.names.get(function).owner, args.first());
            match itself.filter(|itself| *itself || !rests) {
                Some(true) => self.in_reference(callee, start, &[function], Use::Called)?,
                Some(false) => {
                    self.report(callee, Reason::WrongSign, About::Entry(function), start);
                }
                None => {
                    self.report(
                        callee,
                        Reason::MaybeWrongSign,
                        About::Entry(function),
                        start,
                    );
                }
            }
            args = args.get(1..).unwrap_or_default();
        }
        let name = &self.names.get(function).name;
        // What these give depends on more than the reference says.
        if name == "setmetatable" || name == "require" {
            return Ok(Ty::Unknown);
        }
        match self.takes_a_class(function)? {
            Some(gives) => self.class_named(id, callee, function, args.first(), gives),
            None => self.returns(function),
        }
    }

    /// Whether a method of `owner` that is called with `.` gets what it is called on: `part.Destroy(part)` is
    /// right; `part.Destroy()` and `Debris.AddItem(part, 5)`, where `part` is no `Debris`, can't be.
    fn is_on_itself(&self, owner: At, first: Option<&NodeId>) -> Option<bool> {
        let first = first.map_or(&Ty::Nil, |first| &self.types[*first]);
        let is_or_is_below =
            |class: At, above: At| class == above || self.above(class).contains(&above);
        let datatype = |name| Some(self.datatype(name) == Some(owner));
        match first {
            Ty::Unknown | Ty::Own { metatable: true } => None,
            Ty::Object { class, .. } | Ty::Child(class) if is_or_is_below(*class, owner) => {
                Some(true)
            }
            // It can be of a class below its own that has the method.
            Ty::Child(class)
            | Ty::Object {
                class,
                exact: false,
            } if is_or_is_below(owner, *class) => None,
            Ty::Object { class, .. } | Ty::Child(class) => {
                let settled = self.names.has_engine_data() && !self.names.lacks_a_parent(*class);
                settled.then_some(false)
            }
            Ty::Value(at) => Some(*at == owner),
            Ty::Enums => datatype("Enums"),
            Ty::Enum(_) => datatype("Enum"),
            Ty::Item => datatype("EnumItem"),
            Ty::Event(_) => datatype("RBXScriptSignal"),
            _ => Some(false),
        }
    }

    /// Whether the first argument of `function` is a class's name, and what a call gives then.
    fn takes_a_class(&mut self, function: At) -> Result<Option<Gives>> {
        let owner = self.names.get(function).owner;
        // What makes objects has the name of their class, so this one takes the class to make.
        if self.kind(function) == "constructor"
            && !self
                .names
                .types(Some("class"), &self.names.get(owner).name)
                .is_empty()
        {
            return Ok(Some(Gives::New));
        }
        let parameters = self.field(function, "parameters")?;
        let first = parameters.as_ref().and_then(|all| all.get(0));
        let text = |field| first.and_then(|first| first.get(field)?.as_str());
        let says_class =
            text("name").is_some_and(|name| name.to_lowercase().ends_with("classname"));
        if !says_class || text("type") != Some("string") {
            return Ok(None);
        }
        if self.kind(owner) == "class" && self.names.is_provider(owner) {
            return Ok(Some(Gives::Service));
        }
        Ok(Some(match self.returns(function)? {
            Ty::Object { .. } => Gives::AtLeast,
            _ => Gives::Other,
        }))
    }

    /// A call with a class's name, such as `Instance.new("Widget")`.
    fn class_named(
        &mut self,
        id: NodeId,
        callee: NodeId,
        function: At,
        arg: Option<&NodeId>,
        gives: Gives,
    ) -> Result<Ty> {
        let owner = self.names.get(function).owner;
        // Some object, where nobody can say which.
        let some = match gives {
            Gives::New => match self.names.types(Some("class"), &self.names.get(owner).name)[..] {
                [class, ..] => Ty::Object {
                    class,
                    exact: false,
                },
                [] => Ty::Unknown,
            },
            _ => self.returns(function)?,
        };
        let Some(&arg) = arg else {
            return Ok(some);
        };
        let Ty::Text(Some(text)) = self.types[arg].clone() else {
            self.report_class(id, callee, arg, Reason::BuiltName, None);
            return Ok(some);
        };
        let name = begins(self.slice(&text));
        let Some(&class) = self.names.types(Some("class"), name).first() else {
            let about = About::Missing {
                on: None,
                asked: format!("Class.{name}"),
            };
            self.report_class(id, callee, arg, self.missing(name), Some(about));
            return Ok(some);
        };
        if gives == Gives::Service && !self.names.is_service(class) {
            let about = About::Entry(class);
            self.report_class(id, callee, arg, Reason::NotAService, Some(about));
            return Ok(some);
        }
        let start = self.class_at(callee, arg).start;
        if gives == Gives::New && self.has_tag(class, "NotCreatable")? {
            self.report(id, Reason::NotCreatable, About::Entry(class), start);
        } else {
            self.in_reference(id, start, &[class], Use::Read)?;
        }
        self.shows_the_class(id, callee, arg);
        Ok(match gives {
            Gives::Other => some,
            Gives::New | Gives::Service => Ty::Object { class, exact: true },
            Gives::AtLeast => Ty::Object {
                class,
                exact: false,
            },
        })
    }

    /// Where the class's name is: in the call or, when a variable has it, the call itself.
    fn class_at(&self, callee: NodeId, arg: NodeId) -> Span {
        let node = &self.script.nodes[arg];
        if node.name.is_empty() {
            self.script.nodes[callee].name.clone()
        } else {
            node.name.clone()
        }
    }

    fn report_class(
        &mut self,
        id: NodeId,
        callee: NodeId,
        arg: NodeId,
        reason: Reason,
        about: Option<About>,
    ) {
        let start = self.class_at(callee, arg).start;
        self.report(id, reason, about.unwrap_or(About::Itself), start);
        self.shows_the_class(id, callee, arg);
    }

    /// Lets the finding about a call with a class's name, if there is one, show all of the call.
    fn shows_the_class(&mut self, id: NodeId, callee: NodeId, arg: NodeId) {
        let name = self.class_at(callee, arg);
        let start = self.script.nodes[callee].start;
        // Not the bracket of `pcall(Instance.new, "Widget")`.
        let opens = self.text[self.script.nodes[callee].name.end..].trim_start();
        let closes = opens.starts_with('(') && self.text[name.end..].starts_with(')');
        if self.reports
            && let Some(found) = self.found.get_mut(&id)
        {
            found.written = start.min(name.start)..name.end + usize::from(closes);
        }
    }

    // Types the script names.

    fn type_names(&mut self) -> Result<()> {
        let script = self.script;
        for (number, of) in script.type_names.iter().enumerate() {
            if of.name.start >= self.end {
                continue;
            }
            let name = self.slice(&of.name);
            let id = script.nodes.len() + number;
            let found = |reason, about| Found {
                reason,
                why: reason,
                about,
                at: of.name.start,
                written: of.name.clone(),
            };
            if of.of_enum {
                match self.names.types(Some("enum"), name).first() {
                    Some(&at) if self.is_deprecated(at)? => {
                        self.found
                            .insert(id, found(Reason::Deprecated, About::Entry(at)));
                    }
                    Some(_) => {}
                    None if self.is_mentioned_enum(name)? => {
                        (self.found).insert(id, found(Reason::OnlyMentioned, About::Itself));
                        self.judged.unsure += 1;
                        continue;
                    }
                    None => {
                        let about = About::Missing {
                            on: None,
                            asked: format!("Enum.{name}"),
                        };
                        self.found.insert(id, found(self.missing(name), about));
                    }
                }
                self.judged.judged += 1;
                continue;
            }
            if script.own_types.contains(name) || LUAU_TYPES.contains(&name) {
                continue;
            }
            let types = self.names.types(None, name);
            let usable = |at: &&At| ["class", "datatype"].contains(&self.kind(**at));
            match types.iter().find(usable) {
                Some(&at) if self.is_deprecated(at)? => {
                    self.found
                        .insert(id, found(Reason::Deprecated, About::Entry(at)));
                }
                Some(_) => {}
                None if types.is_empty() && self.mentioned()?.types.contains(name) => {
                    (self.found).insert(id, found(Reason::OnlyMentioned, About::Itself));
                    self.judged.unsure += 1;
                    continue;
                }
                None => {
                    let about = About::Missing {
                        on: None,
                        asked: name.to_string(),
                    };
                    self.found.insert(id, found(self.missing(name), about));
                }
            }
            self.judged.judged += 1;
        }
        Ok(())
    }

    fn is_deprecated(&mut self, at: At) -> Result<bool> {
        self.has_tag(at, "Deprecated")
    }

    fn has_tag(&mut self, at: At, tag: &str) -> Result<bool> {
        Ok(is_among(tag, self.field(at, "tags")?.as_ref()))
    }
}

/// The names that the reference uses itself.
#[derive(Debug, Default)]
struct Mentioned {
    types: HashSet<String>,
    /// `Finish` and `Finish.Matte`, where it writes `Enum.Finish.Matte`.
    enums: HashSet<String>,
}

impl Mentioned {
    /// Takes the enums and their items out of a text.
    fn add_enums(&mut self, text: &str) {
        for after in text.split("Enum.").skip(1) {
            let mut names = after.split(|c: char| !c.is_alphanumeric() && c != '_');
            let name = names.next().unwrap_or_default();
            if after[name.len()..].starts_with('.')
                && let Some(item) = names.next().filter(|item| !item.is_empty())
            {
                self.enums.insert(format!("{name}.{item}"));
            }
            self.enums.insert(name.into());
        }
    }
}

fn mentioned(snapshot: &Snapshot) -> Result<Mentioned> {
    let mut found = Mentioned::default();
    let is_letter = |c: char| c.is_alphanumeric() || c == '_';
    let mut types = (snapshot.db())
        .prepare(
            "SELECT value FROM engine_data
             WHERE field IN ('type', 'return_type', 'parameters', 'returns')",
        )
        .map_err(unreadable)?;
    let mut rows = types.query([]).map_err(unreadable)?;
    while let Some(row) = rows.next().map_err(unreadable)? {
        let json: String = row.get(0).map_err(unreadable)?;
        let value = serde_json::from_str(&json).unwrap_or(serde_json::Value::Null);
        let of =
            |one: &serde_json::Value| Some(one.get("type").unwrap_or(one).as_str()?.to_string());
        let all = match &value {
            serde_json::Value::Array(all) => all.iter().filter_map(of).collect(),
            one => Vec::from_iter(of(one)),
        };
        for of in all {
            // Not the fields of a table, which stand before a colon.
            let words = of.split_inclusive(|c| !is_letter(c));
            let words = words.filter(|word| !word.ends_with(':'));
            let words = words.map(|word| word.trim_end_matches(|c| !is_letter(c)));
            let words = words.filter(|word| !word.is_empty() && !NOTATION.contains(word));
            found.types.extend(words.map(String::from));
            found.add_enums(&of);
        }
    }
    let mut texts = (snapshot.db())
        .prepare("SELECT coalesce(summary, '') || ' ' || coalesce(description, '') FROM symbol")
        .map_err(unreadable)?;
    let mut rows = texts.query([]).map_err(unreadable)?;
    while let Some(row) = rows.next().map_err(unreadable)? {
        let text: String = row.get(0).map_err(unreadable)?;
        found.add_enums(&text);
    }
    Ok(found)
}

/// A field of the engine data, where there is one.
pub(super) fn engine_data(
    snapshot: &Snapshot,
    names: &Names,
    at: At,
    field: &str,
) -> Result<Option<serde_json::Value>> {
    let value: Option<String> = (snapshot.db())
        .query_row(
            "SELECT value FROM engine_data WHERE symbol = ?1 AND field = ?2",
            [&*names.get(at).id, field],
            |row| row.get(0),
        )
        .optional()
        .map_err(unreadable)?;
    Ok(value.and_then(|json| serde_json::from_str(&json).ok()))
}

/// Whether Roblox marks this entry as deprecated.
pub(super) fn is_deprecated(snapshot: &Snapshot, names: &Names, at: At) -> Result<bool> {
    has_tag(snapshot, names, at, "Deprecated")
}

/// Whether the reference has this tag on an entry.
pub(super) fn has_tag(snapshot: &Snapshot, names: &Names, at: At, tag: &str) -> Result<bool> {
    let tags = engine_data(snapshot, names, at, "tags")?;
    Ok(is_among(tag, tags.as_ref()))
}

/// The values of a table that aren't written as `name = value`.
fn without_names(values: &[(script::Key, NodeId)]) -> impl Iterator<Item = NodeId> {
    let named = |key: &script::Key| matches!(key, script::Key::Name(_));
    let values = values.iter().filter(move |(key, _)| !named(key));
    values.map(|(_, value)| *value)
}

fn is_among(tag: &str, tags: Option<&serde_json::Value>) -> bool {
    let tags = tags.and_then(serde_json::Value::as_array);
    tags.is_some_and(|tags| tags.iter().any(|one| one == tag))
}
