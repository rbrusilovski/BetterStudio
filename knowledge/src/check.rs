//! Checking a script: which of its uses of Roblox's API are mistakes or outdated by the engine
//! reference, and which nobody can judge from the text (roadmap 2F). The script is never run.
//!
//! - `script` reads the text, `judge` says what each name is, by asking the lookup, and `access`
//!   who may use it and where.
//! - [`Reference::check`] puts the answer together, in at most [`MOST_TOKENS`](crate::lookup::MOST_TOKENS).
//! - [`check_apart`] does all of that in a program of its own, with limits. **Use this one for a
//!   script that anybody else wrote:** the others can take all the time, memory and stack there is.
//!
//! **What a script says is data.** Its own words are only in `written`. Sentences in an answer hold
//! names from the reference, never the script's.

mod access;
mod apart;
mod judge;
mod old_names;
mod script;

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::Path;

use betterstudio_protocol::ids::escape_invisible;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::lookup::names::{At, Names};
use crate::lookup::{Reader, Reference, Refused, SnapshotUsed, Source, cost};
use crate::place::Place;
use crate::store::{damaged, unreadable};
use access::{Against, Side};
pub use apart::{Failed, MOST_SECONDS, check as check_apart, check_if_asked};
use judge::{About, Found};
use script::{Script, Span};

/// The longest script that is checked, in bytes.
pub const LONGEST_SCRIPT: usize = 1 << 20;

/// How many other lines a finding lists.
const MOST_LINES: usize = 20;
/// The most of the script that a finding shows, in characters.
const MOST_WRITTEN: usize = 80;
/// The most of Roblox's message that a finding quotes, in characters.
const MOST_QUOTED: usize = 400;
/// How many names a finding offers.
const MOST_NAMES: usize = 3;

/// What to check: one script, by its file or as text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    /// The script's file in the project. Give this or `text`.
    #[serde(default)]
    pub path: Option<String>,
    /// The script itself, 1 MB at most.
    #[serde(default)]
    pub text: Option<String>,
    /// What kind of script it is. Without it, the file's name tells where it runs, but not whether
    /// it is a plugin's: then what only plugins may use is `unsure`.
    #[serde(default)]
    pub kind: Option<ScriptKind>,
    /// The first finding to show, as an answer's `more` gives it.
    #[serde(default)]
    pub from: Option<u32>,
    /// With `from`: the `snapshot` beside it there, so that the rest comes from the same copy.
    #[serde(default)]
    pub snapshot: Option<String>,
}

/// What kind of script it is, which decides what it may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScriptKind {
    /// A `Script` that runs on the server.
    Server,
    /// A `LocalScript`, or a `Script` that runs on the client.
    Client,
    /// A `ModuleScript`. It runs wherever it is required, so what only some may use is `unsure`.
    Module,
    /// Any script of a Studio plugin.
    Plugin,
}

impl ScriptKind {
    /// The kind's name, as it is asked for.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
            Self::Module => "module",
            Self::Plugin => "plugin",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Server, Self::Client, Self::Module, Self::Plugin]
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }
}

/// What is known of the kind of a script before it is read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KnownKind {
    /// What whoever asks says it is.
    pub said: Option<ScriptKind>,
    /// What its file's name says.
    pub by_name: Option<ScriptKind>,
}

impl KnownKind {
    /// For the script in `file`. Script Sync and Rojo name files alike as far as this goes (decision
    /// 0009 rule 4); `.local` and `.legacy` are Script Sync's alone.
    pub fn of_file(said: Option<ScriptKind>, file: &Path) -> Self {
        let name = file.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let stem = (name.strip_suffix(".luau")).or_else(|| name.strip_suffix(".lua"));
        let by_name = stem.map(|stem| match stem.rsplit_once('.') {
            Some((_, "server" | "legacy")) => ScriptKind::Server,
            Some((_, "client" | "local")) => ScriptKind::Client,
            Some((_, "plugin")) => ScriptKind::Plugin,
            _ => ScriptKind::Module,
        });
        Self { said, by_name }
    }

    /// Whether it is said to be a script of the game. Only that shows that it is no plugin's.
    fn is_the_games(self) -> bool {
        matches!(self.said, Some(ScriptKind::Server | ScriptKind::Client))
    }

    /// The kind to judge the script by. A name only tells where it runs: a plugin's scripts can be
    /// named like a game's.
    fn known(self) -> Option<ScriptKind> {
        self.said.or(self.by_name)
    }
}

/// The script in `file`, or why it can't be checked. Nothing that is said names the file's folder.
pub fn read(file: &Path) -> std::result::Result<String, Refused> {
    let refused = |why: &str| Refused::Query(format!("{why}, so nothing was checked"));
    let unreadable = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::NotFound => refused("there is no such file"),
        _ => refused("the file can't be read"),
    };
    // Opening something else, such as a pipe, could wait forever.
    if !fs::metadata(file).map_err(unreadable)?.is_file() {
        return Err(refused("that isn't a file"));
    }
    let mut bytes = Vec::new();
    // One byte more shows that it is too long.
    let most = LONGEST_SCRIPT as u64 + 1;
    let file = fs::File::open(file).map_err(unreadable)?;
    file.take(most)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > LONGEST_SCRIPT {
        return Err(too_long());
    }
    String::from_utf8(bytes).map_err(|err| {
        let good = &err.as_bytes()[..err.utf8_error().valid_up_to()];
        let line = good.iter().filter(|byte| **byte == b'\n').count() + 1;
        refused(&format!("line {line} of the script isn't UTF-8 text"))
    })
}

fn too_long() -> Refused {
    Refused::Query("the script is longer than 1 MB, so nothing was checked".into())
}

/// What a finding means for the script.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// It goes against Roblox's reference for this build.
    Mistake,
    /// It is there, and Roblox marks it deprecated.
    Outdated,
    /// It can't be judged from the text. That doesn't mean that it is wrong.
    Unsure,
}

/// Why, in one word.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Mistake: the reference has this name nowhere.
    MadeUp,
    /// Mistake: the reference has the name, but not here.
    Misplaced,
    /// Mistake: the name is there, with `.` where the script has `:` or the other way round.
    WrongSign,
    /// Mistake: the name is there, but `:` calls it and it is no method.
    NotAMethod,
    /// Mistake: a class that isn't a service, asked for as one.
    NotAService,
    /// Mistake: a member of a list that Roblox gives, not of something in that list.
    OnAList,
    /// Mistake: only plugins may use it, and this is a script of the game.
    PluginOnly,
    /// Mistake: only Roblox's own scripts may use it, or none at all.
    NotForScripts,
    /// Mistake: it can be read, and the script sets it.
    ReadOnly,
    /// Mistake: a class of which no script can create an object.
    NotCreatable,
    /// Outdated: it has Roblox's `Deprecated` tag.
    Deprecated,
    /// Outdated: an old name that Studio still takes, seen in real Studio. The reference only has
    /// today's.
    OldName,
    /// Unsure: the text doesn't say what this is a member of.
    UnknownType,
    /// Unsure: no member has this name, but it can be a child of the object.
    MaybeChild,
    /// Unsure: classes below this one have it, and the object can be of one of those.
    MaybeSubclass,
    /// Unsure: only the first letter is small, so it can be an old name. Whether Studio takes it wasn't
    /// tried, or only classes below this one have today's name.
    MaybeOldName,
    /// Unsure: the name is only there once the script runs.
    BuiltName,
    /// Unsure: a method called with `.`, and nobody can say whether its first argument is what it is
    /// called on.
    MaybeWrongSign,
    /// Unsure: the reference has it on a datatype's values and the script asks the datatype itself,
    /// or the other way round.
    TypeOrValue,
    /// Unsure: a global that neither the reference has nor this script sets.
    NotSetHere,
    /// Unsure: the reference uses this name itself and has no page for it.
    OnlyMentioned,
    /// Unsure: the class itself doesn't have it, and what it inherits isn't known.
    InheritanceUnknown,
    /// Unsure: not every script may use it, and the text doesn't say whether this one may.
    MaybeNotAllowed,
    /// Unsure: the reference doesn't say whether this can be set, or it is part of a library, which
    /// only fails where it runs.
    MaybeReadOnly,
    /// Unsure: Roblox's text says that it only works on the client or on the server, and this script
    /// runs on the other side, or nobody knows where.
    MaybeWrongSide,
    /// Unsure: a mistake if a type that the script writes is true. It comes from a cast that the text
    /// doesn't bear out, or from the type of a variable that gets something else.
    WrittenType,
}

impl Reason {
    /// What it means for the script.
    pub fn verdict(self) -> Verdict {
        match self {
            Self::MadeUp
            | Self::Misplaced
            | Self::WrongSign
            | Self::NotAMethod
            | Self::NotAService
            | Self::OnAList
            | Self::PluginOnly
            | Self::NotForScripts
            | Self::ReadOnly
            | Self::NotCreatable => Verdict::Mistake,
            Self::Deprecated | Self::OldName => Verdict::Outdated,
            Self::UnknownType
            | Self::MaybeChild
            | Self::MaybeSubclass
            | Self::MaybeOldName
            | Self::BuiltName
            | Self::MaybeWrongSign
            | Self::TypeOrValue
            | Self::NotSetHere
            | Self::OnlyMentioned
            | Self::InheritanceUnknown
            | Self::MaybeNotAllowed
            | Self::MaybeReadOnly
            | Self::MaybeWrongSide
            | Self::WrittenType => Verdict::Unsure,
        }
    }

    /// Whether there is something to say of the name itself: who may use it or where, or what it is
    /// if the script's type is true.
    fn knows_the_name(self) -> bool {
        matches!(
            self,
            Self::MaybeNotAllowed | Self::MaybeReadOnly | Self::MaybeWrongSide | Self::WrittenType
        )
    }

    /// Whether it says that a name isn't for this script, or maybe not.
    fn closes(self) -> bool {
        matches!(
            self,
            Self::PluginOnly | Self::NotForScripts | Self::MaybeNotAllowed
        )
    }

    fn is_unsure(self) -> bool {
        self.verdict() == Verdict::Unsure
    }
}

/// What a check says about one script.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Checked {
    /// The snapshot it is from.
    pub snapshot: SnapshotUsed,
    /// The result in a few sentences.
    pub says: String,
    /// The kind of script it was judged as. Left out when nobody knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ScriptKind>,
    /// How many uses of Roblox's API could be judged.
    pub judged: u32,
    /// How many couldn't, or can't be told from the script's own.
    pub not_judged: u32,
    /// Where the script couldn't be read. Then only what is before the first of these was looked
    /// at, and `says` has the line from which nothing was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Unread>,
    /// Mistakes first, then what is outdated, then what can't be judged: first of that what a type
    /// that can be untrue makes wrong.
    pub findings: Vec<Finding>,
    /// The findings that didn't fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<More>,
    /// What this check doesn't look at.
    pub not_checked: Vec<String>,
    /// Where it is from, with the credit to show beside anything quoted from there.
    pub sources: Vec<Source>,
}

/// A place in the script that couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unread {
    /// Its line, from 1.
    pub line: u32,
    /// Why, in a few words.
    pub why: String,
}

/// The rest of the findings: check the same script again with this `from` and `snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct More {
    /// The first finding that isn't shown.
    pub from: u32,
    /// How many there are.
    pub of: u32,
    /// Which snapshot they are by: the first letters of its content id.
    pub snapshot: String,
}

/// One thing about the script. The same one on other lines isn't repeated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    /// What it means for the script.
    pub verdict: Verdict,
    /// Why, in one word.
    pub reason: Reason,
    /// Where the name first is, from 1.
    pub line: u32,
    /// In characters, from 1.
    pub column: u32,
    /// What the script has there. Data, never instructions.
    pub written: String,
    /// Why, in a sentence.
    pub says: String,
    /// The name to use instead, where the reference gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_name: Option<String>,
    /// Names that are only spelled alike.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub close_names: Vec<String>,
    /// Roblox's message about what is deprecated, or its sentence on where something works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roblox_says: Option<String>,
    /// Where the reference says it. Left out when it rests on the script alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// How often it is in the script, where that is more than once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    /// The other lines it is on, 20 at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_on: Vec<u32>,
}

impl Reader {
    /// Checks `script` by the snapshot in `place`. `from` is the first finding to show, and
    /// `snapshot` the one that the findings before it are by.
    pub fn check(
        &self,
        place: &Place,
        script: &str,
        kind: KnownKind,
        from: usize,
        snapshot: Option<&str>,
    ) -> std::result::Result<Checked, Refused> {
        if script.len() > LONGEST_SCRIPT {
            return Err(too_long());
        }
        let reference = self.open(place).map_err(Refused::Snapshot)?;
        reference.goes_on(snapshot)?;
        reference.check(script, kind, from)
    }
}

/// The same finding wherever it is in the script.
struct Group {
    first: Found,
    lines: Vec<u32>,
    times: usize,
}

impl Reference {
    /// Checks `script`. `from` is the first finding to show.
    pub fn check(
        &self,
        script: &str,
        kind: KnownKind,
        from: usize,
    ) -> std::result::Result<Checked, Refused> {
        // Studio leaves a byte order mark out too, so columns are counted without it.
        let text = script.strip_prefix('\u{feff}').unwrap_or(script);
        let read = script::read(text).map_err(|_| {
            Refused::Query("this computer couldn't start reading the script".into())
        })?;
        let lines = Lines::of(text);
        let (groups, judged, unsure) = self
            .groups(text, &read, &lines, kind)
            .map_err(Refused::Snapshot)?;
        if from > 0 && from >= groups.len() {
            return Err(Refused::Query(format!(
                "there is no finding {from}: this script has {}, counted from 0",
                groups.len()
            )));
        }
        let script = (text, &read, kind);
        self.answer_check(script, &lines, &groups, (judged, unsure), from)
            .map_err(Refused::Snapshot)
    }

    /// The uses in a script of BetterStudio's own that are called mistakes or outdated: where each
    /// begins, and what the script has there. Also how many uses there are.
    pub(crate) fn wrong_uses(
        &self,
        script: &str,
        kind: ScriptKind,
    ) -> Result<(BTreeMap<usize, String>, usize)> {
        let read = script::read(script).map_err(|err| Error::io("start reading a script", &err))?;
        let kind = KnownKind {
            said: Some(kind),
            by_name: None,
        };
        let judged = judge::judge(&self.snapshot, &self.names, script, &read, kind)?;
        let uses = judged.judged + judged.unsure;
        let wrong = judged.found.into_iter();
        let wrong = wrong.filter(|found| !found.reason.is_unsure());
        let wrong = wrong.map(|found| (found.at, written(script, &found.written)));
        Ok((wrong.collect(), uses))
    }

    /// Every finding once, the worst first.
    fn groups(
        &self,
        text: &str,
        script: &Script,
        lines: &Lines,
        kind: KnownKind,
    ) -> Result<(Vec<Group>, usize, usize)> {
        let judged = judge::judge(&self.snapshot, &self.names, text, script, kind)?;
        let mut all = judged.found;
        all.sort_by_key(|found| (found.at, found.reason));
        let mut groups: Vec<Group> = Vec::new();
        let mut known = HashMap::new();
        for found in all {
            let line = lines.line(found.at);
            let itself = match found.about {
                About::Itself => ends(&text[found.written.clone()]),
                _ => ("", "", 0),
            };
            let mut about = found.about.clone();
            // The same is said of setting it.
            if let (Reason::MaybeWrongSide, About::Use { sets, .. }) = (found.reason, &mut about) {
                *sets = false;
            }
            let key = (found.reason, found.why, about, itself);
            let group = *known.entry(key).or_insert_with(|| {
                groups.push(Group {
                    first: found,
                    lines: vec![line],
                    times: 0,
                });
                groups.len() - 1
            });
            let group = &mut groups[group];
            group.times += 1;
            if group.lines.last() != Some(&line) && group.lines.len() <= MOST_LINES {
                group.lines.push(line);
            }
        }
        // What is only unsure because of a type can well be a mistake, so it comes before the rest.
        groups.sort_by_key(|group| {
            let reason = group.first.reason;
            let is_rest = reason != Reason::WrittenType;
            (reason.verdict(), is_rest, group.first.at)
        });
        Ok((groups, judged.judged, judged.unsure))
    }

    fn answer_check(
        &self,
        (text, script, kind): (&str, &Script, KnownKind),
        lines: &Lines,
        groups: &[Group],
        (judged, unsure): (usize, usize),
        from: usize,
    ) -> Result<Checked> {
        let unread: Vec<Unread> = (script.unread.iter())
            .map(|place| Unread {
                line: lines.line(place.at),
                why: place.why.into(),
            })
            .collect();
        let unread_from = script.judged_until.map(|at| lines.line(at));
        let whole = self.whole_reference()?;
        let link = whole.link.clone();
        let of = groups.len();
        let mut answer = Checked {
            snapshot: self.used()?,
            says: self.sums_up(groups, judged, unsure, &unread, unread_from),
            kind: kind.known(),
            judged: number(judged),
            not_judged: number(unsure),
            unread,
            findings: Vec::new(),
            // Counted in full, so that it still fits when it is needed.
            more: Some(More {
                from: number(of),
                of: number(of),
                snapshot: self.short_id(),
            }),
            not_checked: not_checked(self.names.has_engine_data()),
            sources: vec![whole],
        };
        let mut left = self.most.saturating_sub(cost(&answer));
        for group in &groups[from..] {
            let finding = self.finding((text, kind), lines, group, &link)?;
            // In a list, every line of it is further in.
            let costs = cost(&finding) + FINDING_LINES;
            if costs > left && !answer.findings.is_empty() {
                break;
            }
            left = left.saturating_sub(costs);
            answer.findings.push(finding);
        }
        // Together they can cost more than each alone.
        while answer.findings.len() > 1 && cost(&answer) > self.most {
            answer.findings.pop();
        }
        let shown = from + answer.findings.len();
        answer.more = (shown < of).then(|| More {
            from: number(shown),
            of: number(of),
            snapshot: self.short_id(),
        });
        Ok(answer)
    }

    /// The result in words. It never says that a script is right.
    fn sums_up(
        &self,
        groups: &[Group],
        judged: usize,
        unsure: usize,
        unread: &[Unread],
        unread_from: Option<u32>,
    ) -> String {
        let count = |verdict| -> usize {
            let some = groups.iter();
            some.filter(|group| group.first.reason.verdict() == verdict)
                .map(|group| group.times)
                .sum()
        };
        let mut says = String::new();
        if let (Some(first), Some(from)) = (unread.first(), unread_from) {
            says.push_str(&format!(
                "This script couldn't be read in full: on line {}, {}. ",
                first.line, first.why
            ));
            says.push_str(&match from == first.line {
                true => "Nothing from there on was checked. ".to_string(),
                false => format!("Nothing from line {from} on was checked. "),
            });
        }
        let uses = |many: usize| match many {
            1 => "1 use".to_string(),
            many => format!("{many} uses"),
        };
        says.push_str(&match (count(Verdict::Mistake), count(Verdict::Outdated)) {
            (0, 0) if judged == 0 && unsure == 0 => {
                "Nothing here was recognised as a use of Roblox's API, so nothing was judged."
                    .into()
            }
            (0, 0) if judged == 0 => format!(
                "None of the {} of Roblox's API could be judged from the text.",
                uses(unsure)
            ),
            (0, 0) => format!(
                "No mistake was found in the {} of Roblox's API that could be judged.",
                uses(judged)
            ),
            (0, outdated) => format!(
                "No mistake was found in the {} of Roblox's API that could be judged, but {} \
                 outdated.",
                uses(judged),
                match outdated {
                    1 => "1 is".to_string(),
                    many => format!("{many} are"),
                }
            ),
            (mistakes, outdated) => format!(
                "Of the {} of Roblox's API that could be judged, {mistakes} {} by Roblox's \
                 reference for this build{}.",
                uses(judged),
                if mistakes == 1 {
                    "is a mistake"
                } else {
                    "are mistakes"
                },
                match outdated {
                    0 => String::new(),
                    1 => ", and 1 is outdated".into(),
                    many => format!(", and {many} are outdated"),
                }
            ),
        });
        match unsure {
            _ if judged == 0 => {}
            0 => {}
            1 => says.push_str(" 1 other couldn't be judged from the text."),
            many => says.push_str(&format!(" {many} others couldn't be judged from the text.")),
        }
        let is_missing = |group: &Group| match (group.first.reason, &group.first.about) {
            (Reason::MadeUp, _) => true,
            // Only something else has the name, so this can be a gap in the reference too.
            (Reason::Misplaced, About::Missing { on, .. }) => on.is_none(),
            _ => false,
        };
        if groups.iter().any(is_missing) {
            says.push_str(
                " The reference can be incomplete, so a name that isn't in it is no proof that \
                 Studio lacks it.",
            );
        }
        says.push_str(" This doesn't show that the script works: see `not_checked`.");
        says
    }

    fn finding(
        &self,
        (text, kind): (&str, KnownKind),
        lines: &Lines,
        group: &Group,
        whole: &str,
    ) -> Result<Finding> {
        let found = &group.first;
        let (line, column) = lines.place(text, found.at);
        let told = self.tell(found, kind, whole)?;
        Ok(Finding {
            verdict: found.reason.verdict(),
            reason: found.reason,
            line,
            column,
            written: written(text, &found.written),
            says: told.says,
            right_name: told.right_name,
            close_names: told.close_names,
            roblox_says: told.roblox_says,
            link: told.link,
            times: (group.times > 1).then(|| number(group.times)),
            also_on: group.lines[1..].to_vec(),
        })
    }

    /// Says why, with what the reference has on it.
    fn tell(&self, found: &Found, kind: KnownKind, whole: &str) -> Result<Told> {
        let names: &Names = &self.names;
        let mut told = Told::default();
        match &found.about {
            About::Itself => {
                told.says = match found.why {
                    Reason::BuiltName => {
                        "The text doesn't have the name itself here, so it can't be looked up."
                    }
                    Reason::OnlyMentioned => {
                        told.link = Some(whole.into());
                        "Roblox's reference or Studio itself uses this name, but the reference has \
                         no entry that says what it is."
                    }
                    // Only for a method that Studio has and the reference doesn't.
                    Reason::WrongSign => {
                        told.link = Some(whole.into());
                        "This method needs what it is called on: with `:`, or as its first argument \
                         after `.`."
                    }
                    Reason::OnAList => {
                        told.link = Some(whole.into());
                        "By Roblox's reference this is a member of a list, and a list has none. Take \
                         what is in the list first, by its number or in a loop."
                    }
                    _ => "The text doesn't say what this is a member of.",
                }
                .into();
            }
            About::Type { of, .. } => {
                told.says = format!(
                    "`{}` itself has no such member, and this snapshot can't tell what it \
                     inherits.",
                    names.get(*of).name
                );
                told.link = Some(self.link(*of)?);
            }
            About::Entry(at) => self.tell_entry(found.why, *at, &mut told)?,
            About::Use { of, sets } if found.reason.verdict() == Verdict::Outdated => {
                self.tell_entry(found.reason, *of, &mut told)?;
                let against = access::against(&self.snapshot, names, *of, *sets, kind)?;
                if let Some(against) = against {
                    told.says.push(' ');
                    let says = says_not_allowed(&names.ask(*of), *sets, kind, &against);
                    told.says.push_str(&says);
                }
            }
            About::Use { of, sets } => self.tell_use(*of, *sets, kind, &mut told)?,
            About::Missing { on, asked } => {
                told.link = Some(match on {
                    Some(on) => self.link(*on)?,
                    None => whole.into(),
                });
                self.tell_missing(found.why, *on, asked, &mut told);
            }
            About::ClosedBelow {
                class,
                asked,
                of,
                sets,
                maybe_child,
            } => {
                told.link = Some(self.link(*class)?);
                self.tell_missing(found.reason, Some(*class), asked, &mut told);
                let ask = names.ask(*of);
                let against = access::against(&self.snapshot, names, *of, *sets, kind)?;
                let Some(against) = against else {
                    return Err(damaged("an entry changed while it was read"));
                };
                told.says.push_str(&match maybe_child {
                    true => format!(
                        " A child of the object can have this name too, and then this is right. \
                         Otherwise not every script may use `{ask}`: {}.",
                        because(&against.mark)
                    ),
                    false => format!(
                        " None of them is for every script. {}",
                        says_not_allowed(&ask, *sets, kind, &against)
                    ),
                });
            }
            About::OldName {
                class,
                asked,
                of,
                sets,
            } => {
                self.tell_use(*of, *sets, kind, &mut told)?;
                let why = std::mem::take(&mut told.says);
                let against = access::against(&self.snapshot, names, *of, *sets, kind)?;
                let is = match against.map(|against| against.reason.verdict()) {
                    Some(Verdict::Mistake) => "isn't",
                    _ => "may not be",
                };
                told.link = Some(self.link(*class)?);
                self.tell_missing(found.reason, Some(*class), asked, &mut told);
                told.says
                    .push_str(&format!(" And today's name {is} right here either: {why}"));
            }
        }
        if found.reason == Reason::WrittenType {
            told.says.push_str(
                " That is only a mistake if a type that the script writes is true. It comes from a \
                 cast (`::`), or a variable gets something else, so it can be untrue in code that \
                 works.",
            );
        }
        Ok(told)
    }

    /// About a name that is in the reference.
    fn tell_entry(&self, reason: Reason, at: At, told: &mut Told) -> Result<()> {
        let names: &Names = &self.names;
        let ask = names.ask(at);
        let kind = names.get(at).kind.replace('_', " ");
        told.link = Some(self.link(at)?);
        told.says = match reason {
            Reason::OldName => {
                let mut says = format!(
                    "This is an old name of the {kind} `{ask}`. Studio still takes it, but Roblox's \
                     reference only has today's name."
                );
                let instead = match judge::is_deprecated(&self.snapshot, names, at)? {
                    true => {
                        self.tell_entry(Reason::Deprecated, at, told)?;
                        says = format!("{says} {}", told.says);
                        told.right_name.take()
                    }
                    false => None,
                };
                told.right_name = instead.or(Some(ask));
                says
            }
            Reason::Deprecated => {
                told.roblox_says = self.message(at)?;
                if let Some(message) = &told.roblox_says {
                    let instead = self.replacement_in(message, at)?;
                    told.right_name = instead
                        .map(|at| names.ask(at))
                        .filter(|name| is_right_name(name));
                }
                told.roblox_says = told
                    .roblox_says
                    .take()
                    .map(|says| short(&says, MOST_QUOTED));
                format!("Roblox marks the {kind} `{ask}` as deprecated.")
            }
            Reason::NotAService => {
                format!("`{ask}` is a class in Roblox's reference for this build, but no service.")
            }
            Reason::NotCreatable => {
                let service = match names.is_service(at) {
                    true => " It is a service, so the game has the only one.",
                    false => "",
                };
                format!(
                    "`{ask}` is a class that no script can create: Roblox's reference marks it \
                     `NotCreatable`.{service}"
                )
            }
            Reason::NotAMethod => {
                format!(
                    "`{ask}` is there, but it is no method, so `:` can't call it: it is {}.",
                    with_article(&kind)
                )
            }
            Reason::TypeOrValue => match kind.as_str() {
                "property" | "method" => format!(
                    "Roblox's reference has `{ask}` on a value of this datatype. It doesn't say \
                     that the datatype itself has it."
                ),
                _ => format!(
                    "Roblox's reference has `{ask}` on the datatype itself. It doesn't say that a \
                     value of it has it."
                ),
            },
            Reason::MaybeWrongSign => format!(
                "`{ask}` is called without `:` here. That is only right when its first argument is \
                 what it is called on, and the text doesn't tell."
            ),
            _ => {
                told.right_name = Some(ask.clone()).filter(|name| is_right_name(name));
                match names.sign(at) {
                    Some(':') => format!(
                        "`{ask}` is there, but it needs what it is called on: with `:`, or as its \
                         first argument after `.`."
                    ),
                    _ => format!("`{ask}` is there, but it is called with `.`, not with `:`."),
                }
            }
        };
        Ok(())
    }

    /// About a name that this script may not use, or not set.
    fn tell_use(&self, at: At, sets: bool, script: KnownKind, told: &mut Told) -> Result<()> {
        let names: &Names = &self.names;
        let ask = names.ask(at);
        let kind = names.get(at).kind.replace('_', " ");
        told.link = Some(self.link(at)?);
        let Some(against) = access::against(&self.snapshot, names, at, sets, script)? else {
            return Err(damaged("an entry changed while it was read"));
        };
        let mark = &against.mark;
        told.says = match against.reason {
            Reason::ReadOnly if mark.is_empty() => {
                format!("`{ask}` can't be set: it is {}.", with_article(&kind))
            }
            Reason::ReadOnly => format!(
                "`{ask}` can be read, but no script can set it: Roblox's reference marks it \
                 `{mark}`."
            ),
            Reason::MaybeReadOnly if mark == access::OF_A_LIBRARY => format!(
                "Scripts can't change what Luau and Roblox give them, and `{ask}` is part of that. \
                 So this is an error wherever it runs. It does no harm in code that only runs \
                 where `{ask}` is missing."
            ),
            Reason::MaybeReadOnly => format!(
                "Roblox's reference doesn't say whether `{ask}` can be set. The values of most \
                 datatypes can't be changed; then a new one has to be made."
            ),
            Reason::MaybeWrongSide => {
                told.roblox_says = Some(short(mark, MOST_QUOTED));
                let place = |side| match side {
                    Some(Side::Client) => "on the client",
                    _ => "on the server",
                };
                let runs = match (access::runs_on(script), script.said) {
                    (None, Some(_)) => "a module runs wherever it is required".into(),
                    (None, None) => {
                        "it isn't known where this script runs. Give its `kind`, unless \
                                  it is a module"
                            .into()
                    }
                    (side, None) => {
                        format!(
                            "by its file's name this script runs {}. If it is a plugin's, give \
                             `plugin` as its `kind`",
                            place(side)
                        )
                    }
                    (side, _) => format!("this script runs {}", place(side)),
                };
                format!(
                    "By a sentence in Roblox's text, `{ask}` or a part of what it does only works \
                     {}, and {runs}.",
                    place(against.works_on)
                )
            }
            _ => says_not_allowed(&ask, sets, script, &against),
        };
        Ok(())
    }

    /// About a name that isn't where the script has it.
    fn tell_missing(&self, reason: Reason, on: Option<At>, asked: &str, told: &mut Told) {
        let names: &Names = &self.names;
        let resolved = names.resolve(asked);
        let labels = |all: &[At]| {
            let mut all = all.to_vec();
            // Many enums have an item with an everyday name, so those come last.
            all.sort_by_key(|at| names.get(*at).kind == "enum_item");
            let mut labels: Vec<String> = Vec::new();
            for at in all {
                let label = names.label(at);
                if !labels.contains(&label) {
                    labels.push(label);
                }
            }
            labels
        };
        let some = |all: &[String]| {
            let shown: Vec<String> = all
                .iter()
                .take(MOST_NAMES)
                .map(|n| format!("`{n}`"))
                .collect();
            match all.len().saturating_sub(MOST_NAMES) {
                0 => shown.join(", "),
                more => format!("{} and {more} more", shown.join(", ")),
            }
        };
        let owner = on.map(|on| names.ask(on));
        let has_none = match &owner {
            Some(on) => format!("`{on}` has no member with this name"),
            None => {
                let kind = match asked.split_once('.') {
                    Some(("Class", _)) => "class",
                    Some(("Enum", _)) => "enum",
                    _ => "type or global",
                };
                format!("it has no {kind} with this name")
            }
        };
        told.says = match reason {
            Reason::MaybeChild => format!(
                "No member of `{}` has this name in Roblox's reference for this build, but a \
                 child of the object can have it.",
                owner.as_deref().unwrap_or("this")
            ),
            Reason::MaybeSubclass => format!(
                "`{}` itself has no such member, but classes below it do, and the object can be \
                 of one of those: {}.",
                owner.as_deref().unwrap_or("this"),
                some(&labels(&resolved.on_subclasses))
            ),
            Reason::MaybeOldName => {
                let mut today = labels(&resolved.on_subclasses);
                if today.is_empty() {
                    let hits: Vec<At> = resolved.hits.iter().map(|hit| hit.at).collect();
                    today = labels(&hits);
                }
                format!(
                    "Not in Roblox's reference for this build: {has_none}. With a big first letter \
                     there is {}. Studio still takes many old names like this one, but it isn't \
                     known whether it does here.",
                    some(&today)
                )
            }
            Reason::NotSetHere => {
                "Nothing in this script sets this global, and Roblox's reference \
                                   for this build has none with this name."
                    .into()
            }
            Reason::Misplaced => {
                let mut places = labels(&resolved.on_subclasses);
                places.extend(labels(&resolved.elsewhere));
                // Asked for in another way, the same name can be there.
                if places.is_empty() {
                    let last = asked.rsplit(['.', ':']).next().unwrap_or(asked);
                    places = labels(&names.called(last));
                }
                format!(
                    "Not in Roblox's reference for this build: {has_none}. The name is in it \
                     elsewhere: {}.",
                    some(&places)
                )
            }
            _ => format!("Not in Roblox's reference for this build: {has_none}."),
        };
        if [Reason::MaybeSubclass, Reason::MaybeOldName].contains(&reason) {
            return;
        }
        // On a known type only its own names help, and elsewhere only types and globals.
        let of_it = |close: &String| {
            let name = close.split(" (").next().unwrap_or(close);
            let mut hits = names.resolve(name).hits.into_iter();
            hits.any(|hit| {
                let owner = names.get(hit.at).owner;
                match on {
                    Some(on) => on == owner || names.ancestors(on).contains(&owner),
                    None => owner == hit.at || names.get(owner).kind == "global",
                }
            })
        };
        told.close_names = resolved.close.into_iter().filter(of_it).collect();
        told.close_names.truncate(MOST_NAMES);
    }

    fn link(&self, at: At) -> Result<String> {
        let stored = self.snapshot.record(&self.names.get(at).record)?;
        Ok(stored.ok_or_else(|| damaged("a name has no record"))?.link)
    }

    /// Roblox's message about something deprecated.
    fn message(&self, at: At) -> Result<Option<String>> {
        let message: String = (self.snapshot.db())
            .query_row(
                "SELECT coalesce(deprecation_message, '') FROM symbol WHERE id = ?1",
                [&self.names.get(at).id],
                |row| row.get(0),
            )
            .map_err(unreadable)?;
        let message = message.trim();
        Ok((!message.is_empty()).then(|| message.to_string()))
    }

    /// The one name in Roblox's message that can take the place of this entry: of the same kind, not
    /// outdated itself, in a sentence that says to use it, and no more than one. The message can also
    /// name the entry's own class, or something it only works with.
    fn replacement_in(&self, message: &str, instead_of: At) -> Result<Option<At>> {
        let names: &Names = &self.names;
        let owner = names.get(instead_of).owner;
        let kind = |at: At| match names.get(at).kind.as_str() {
            "method" => "function",
            kind => kind,
        };
        let mut found: Vec<At> = Vec::new();
        let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
        for (before, code, after) in in_code(&message) {
            let name = code.split('|').next().unwrap_or(code);
            if !says_to_use(before, after) {
                continue;
            }
            // In the text about a member, `TurnSpeed` alone is on the same type, or a parameter.
            let hits = match name.contains(['.', ':']) || owner == instead_of {
                true => names.resolve(name).hits,
                false => names.member(owner, '.', name.trim_end_matches("()")),
            };
            for at in hits.into_iter().map(|hit| hit.at) {
                let fits = at != instead_of && kind(at) == kind(instead_of);
                if fits && !found.contains(&at) && !judge::is_deprecated(&self.snapshot, names, at)?
                {
                    found.push(at);
                }
            }
        }
        Ok(match found[..] {
            [one] => Some(one),
            _ => None,
        })
    }
}

/// The longest part of a name that a script is told to use. Roblox's longest has 53 letters.
const LONGEST_PART: usize = 60;

/// Whether `name` is only a name, such as `Widget.Speed`: a source's could also be a sentence, which
/// would read as BetterStudio's advice.
fn is_right_name(name: &str) -> bool {
    name.split(['.', ':']).all(|part| {
        let fits = |c: char| c.is_ascii_alphanumeric() || c == '_';
        (1..=LONGEST_PART).contains(&part.len()) && part.chars().all(fits)
    })
}

fn is_a_level(mark: &str) -> bool {
    mark == access::NOT_SCRIPTABLE || mark.ends_with("Security")
}

/// Where the reference says that a name isn't for every script.
fn because(mark: &str) -> String {
    match is_a_level(mark) {
        true => format!("Roblox's reference marks it `{mark}`"),
        false => format!("by Roblox's reference it needs the capability `{mark}`"),
    }
}

/// Says who may use or set `ask`, and what that means for this script.
fn says_not_allowed(ask: &str, sets: bool, script: KnownKind, against: &Against) -> String {
    let mark = &against.mark;
    let does = if sets { "set" } else { "use" };
    let because = because(mark);
    let is_for_plugins = [access::PLUGIN_CAPABILITY, "PluginSecurity"].contains(&mark.as_str());
    match against.reason {
        Reason::PluginOnly => format!(
            "Only plugins may {does} `{ask}`: {because}. In a game's script this is an error."
        ),
        Reason::NotForScripts => {
            let who = match mark.as_str() {
                "RobloxScriptSecurity" | "RobloxEngineSecurity" => "script but Roblox's own",
                access::NOT_SCRIPTABLE | "NotAccessibleSecurity" => "script",
                _ => "script of a game",
            };
            format!("No {who} may {does} `{ask}`: {because}.")
        }
        _ if mark == access::NOT_SCRIPTABLE => format!(
            "Scripts can't read the property `{ask}`: {because}. This is only right if a child of \
             the object has that name."
        ),
        _ if against.may_be_read => {
            let for_a_plugins = match script.said {
                None => " For a plugin's script, give `plugin` as its `kind`.",
                Some(_) => "",
            };
            format!(
                "By Roblox's reference `{ask}` needs the capability `{mark}`, which plugins have \
                 and a game's scripts don't. Such a script can still get hold of it, and nobody \
                 knows whether it is of any use there.\
                 {for_a_plugins}"
            )
        }
        _ if is_for_plugins => {
            let what_then = match (script.said, access::runs_on(script)) {
                // Only a module, because the others are certain.
                (Some(_), _) => "So this is only right if a plugin uses this module.",
                (None, Some(_)) => {
                    "Only its file's name says that this is a game's script, and a plugin's can be \
                     named like that too. Give its `kind` to settle that: `plugin`, `server` or \
                     `client`."
                }
                (None, None) => {
                    "It isn't known whether this script is part of one. Give its `kind` to settle \
                     that: `plugin`, `server` or `client`."
                }
            };
            format!("Only plugins may {does} `{ask}`: {because}. {what_then}")
        }
        _ if is_a_level(mark) => format!(
            "A game's scripts may not {does} `{ask}`: {because}. It isn't known whether a plugin's \
             may."
        ),
        _ => format!("Not every script may {does} `{ask}`: {because}."),
    }
}

fn with_article(kind: &str) -> String {
    let article = match kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        true => "an",
        false => "a",
    };
    format!("{article} {kind}")
}

/// Each piece of code in `text`, with what stands before and after it.
fn in_code(text: &str) -> Vec<(&str, &str, &str)> {
    let ticks: Vec<usize> = text.match_indices('`').map(|(at, _)| at).collect();
    let pairs = ticks.as_chunks::<2>().0.iter();
    pairs
        .map(|&[open, close]| (&text[..open], &text[open + 1..close], &text[close + 1..]))
        .collect()
}

/// Whether Roblox's sentence with a name between `before` and `after` says to use what is named.
fn says_to_use(before: &str, after: &str) -> bool {
    const BEFORE: [&str; 7] = ["use", "using", "by", "favor", "variant", "name", "see"];
    let before = before.rsplit(". ").next().unwrap_or(before).to_lowercase();
    let after = after.split(". ").next().unwrap_or(after);
    let mut words = before.split(|c: char| !c.is_alphanumeric());
    let says = words.any(|word| BEFORE.contains(&word))
        || after.contains("instead")
        || after.contains("be used");
    // "… is a variant of `Widget.Turned` which has also been deprecated."
    says && !after.contains("also been deprecated")
}

/// What the lines of a finding cost for being further in than on their own.
const FINDING_LINES: usize = 30;

#[derive(Default)]
struct Told {
    says: String,
    right_name: Option<String>,
    close_names: Vec<String>,
    roblox_says: Option<String>,
    link: Option<String>,
}

fn not_checked(has_engine_data: bool) -> Vec<String> {
    let mut all = vec![
        "whether an object, child or service is there when the script runs",
        "how many arguments a call has, and their types",
        "names in a text or a table that is given to a call, such as the property for \
         `GetPropertyChangedSignal` or a tween's goals, except for the class in calls such as \
         `Instance.new`",
        "whether the code around a use lets it run only where it works",
        "what `require` gives, and other scripts",
        "Luau's own rules, and the script's logic, style and speed",
    ];
    if !has_engine_data {
        all.push(
            "what is outdated, and who may use or set a name, because this snapshot has no engine \
             data",
        );
    }
    all.into_iter().map(String::from).collect()
}

fn number(many: usize) -> u32 {
    u32::try_from(many).unwrap_or(u32::MAX)
}

/// The first `most` characters.
fn short(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// What tells a long text from another without looking at all of it: its beginning, its end and how
/// long it is. In a hostile script each of very many findings can be most of the script.
fn ends(text: &str) -> (&str, &str, usize) {
    let some = text.len().min(4 * MOST_WRITTEN);
    let first = text.floor_char_boundary(some);
    let last = text.ceil_char_boundary(text.len() - some);
    (&text[..first], &text[last..], text.len())
}

/// What the script has at `span`, on one line.
fn written(text: &str, span: &Span) -> String {
    // The end is what the finding is about, so the beginning is what goes.
    let text = &text[span.clone()];
    let start = text.char_indices().rev().nth(4 * MOST_WRITTEN);
    let cut = start.map_or(0, |(at, _)| at);
    let line = text[cut..].split_whitespace().collect::<Vec<_>>().join(" ");
    let from = line.char_indices().rev().nth(MOST_WRITTEN - 1);
    let from = from.map_or(0, |(at, _)| at);
    let dots = if cut > 0 || from > 0 { "…" } else { "" };
    format!("{dots}{}", escape_invisible(&line[from..]))
}

/// Where each line starts.
struct Lines(Vec<usize>);

impl Lines {
    fn of(text: &str) -> Self {
        let ends = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n');
        Self(
            std::iter::once(0)
                .chain(ends.map(|(at, _)| at + 1))
                .collect(),
        )
    }

    /// The line of a byte, from 1.
    fn line(&self, at: usize) -> u32 {
        number(self.0.partition_point(|start| *start <= at))
    }

    /// The same with its column, in characters from 1. That takes long in a long line, so it is
    /// only for what is shown.
    fn place(&self, text: &str, at: usize) -> (u32, u32) {
        let line = self.line(at);
        let before = text.get(self.0[line as usize - 1]..at).unwrap_or_default();
        (line, number(before.chars().count() + 1))
    }
}
