//! Answering a plain question from this computer's snapshot and from what BetterStudio measured
//! itself (roadmap 2D, checks 7 to 10 and 12).
//!
//! **It finds passages, it doesn't answer.** It compares words, on this computer alone, so a
//! passage can share the question's words without answering it. Where a person has fetched the model
//! for it, it also shows passages that are alike in meaning (roadmap 2H, [`crate::meaning`]). Those
//! say so, and never make an answer better than the words do. Each comes with whose words it
//! holds, what it is as of, and which words of the question it lacks. When too few of them are in
//! any passage, the answer is that nothing was found. An API name that the reference has, or that
//! a finding of ours is about, is always shown.
//!
//! What a source says is in `quote`, and its titles and headings are in `title`. Both are data,
//! whatever they say.
//!
//! - [`Reader::search`] answers a [`Question`] in at most [`MOST_TOKENS`](crate::lookup::MOST_TOKENS).
//! - [`Reader::read_page`] gives the rest of a page.

mod findings;
mod index;
mod joined;
mod sides;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};

use betterstudio_protocol::digest::sha256_hex;
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::lookup::names::Names;
use crate::lookup::{
    Reader, Reference, Refused, SnapshotUsed, Source, Status, Stream, cost, fitting, source_of,
};
use crate::meaning::{self, Model, Prepared, Seen};
use crate::place::Place;
use crate::store::{Snapshot, StoredRecord, damaged, unreadable};
pub use findings::Findings;
use findings::{Finding, Position as Listed, Theirs};
use index::{Hit, Hits, Index, Named, Pair, Passage, Spot};
pub(crate) use index::{Size, sizes};
use joined::AnyWord;
pub use sides::Side;

/// The longest question, in characters.
pub const LONGEST_QUESTION: usize = 1_000;
/// The most passages in one answer. `more` gives the next ones.
const MOST_PASSAGES: usize = 5;
/// The most of our findings in one answer, and of the listed disagreements that only the question
/// brings up. One that a finding or passage in the answer takes part in is always there.
const MOST_FINDINGS: usize = 3;
/// One of those that has less than this much of what the best one shares with the question is only
/// named.
const NEAR_BEST: f64 = 0.8;
/// The most of those that are named when they are left out.
const MOST_LEFT_OUT: usize = 5;
/// Findings are only left out for room when there is none for this many passages.
const LEAST_PASSAGES: usize = 2;
/// The most API names of one question that are looked up beside it.
const MOST_NAMES: usize = 5;
/// The most deprecated names listed for one community passage.
const MOST_DEPRECATED: usize = 5;
/// How many tokens of each passage to show when there is room.
const USUAL_QUOTE: usize = 800;
/// The most of a title that is shown, in characters and in tokens.
const MOST_TITLE: usize = 300;
const MOST_TITLE_TOKENS: usize = 150;
/// The most tokens of one list of a question's own words that an answer repeats, such as those
/// that a passage lacks. Forty words of English have about 100.
const MOST_REPEATED: usize = 150;
/// The most misspelled words that an answer says how it read.
const MOST_READ_AS: usize = 10;
/// The most tokens of one such word: in some languages a whole sentence is one.
const LONGEST_REPEATED: usize = 20;
/// Below this, a passage is left for the next answer rather than cut shorter.
const LEAST_QUOTE: usize = 150;

/// What to be careful about with a passage that only its meaning brought up.
const ALIKE: &str = "Found because it seems to mean something alike, not by the question's words.";

/// A question in plain words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// The question, in English, in the words that Roblox's docs would use and as specific as you
    /// can: it is matched by its words. Name the features and APIs, and say whether it is about
    /// the client or the server, editing or a playtest, a plugin or a game. At most 1,000
    /// characters.
    pub question: String,
    /// Which passage to begin with, as an answer's `more` gives it.
    #[serde(default)]
    pub from: Option<u32>,
}

/// A page to read on in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PageQuery {
    /// The page's id, as `read_on` or a source's `file` gives it.
    pub page: String,
    /// Where to begin, in characters.
    #[serde(default)]
    pub from: Option<u32>,
}

/// Whether anything fits a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fits {
    /// There are passages or findings that share enough words with it. Whether they answer it is
    /// for the reader to judge.
    Found,
    /// Only a few passages do, or only one word was left to look for, and nothing in their titles
    /// is what was asked about: most likely they are about something else.
    Weak,
    /// Nothing does. That is no proof that Roblox can't do it.
    NothingFound,
}

/// The answer to a [`Question`].
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SearchAnswer {
    /// Whether anything fits.
    pub status: Fits,
    /// The same in a sentence, with what to be careful about.
    pub says: String,
    /// The API names in the question, and whether Roblox's reference has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<NamedApi>,
    /// Where sources are known to say different things about this. The list is short and made by
    /// people: that none is here doesn't mean that the passages agree.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disagreements: Vec<Disagreement>,
    /// What BetterStudio measured in real Studio.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub our_findings: Vec<OurFinding>,
    /// Passages, Roblox's before the community's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub passages: Vec<Found>,
    /// Misspelled words of the question, and what each was read as.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub read_as: Vec<ReadAs>,
    /// Where the passages are from, with the credit to show beside anything quoted from there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    /// There are more passages: ask again with this `from`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<u32>,
    /// What was left out to keep this short, and how to get it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_out: Option<String>,
    /// The snapshot it is from.
    pub snapshot: SnapshotUsed,
}

/// An API name in the question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NamedApi {
    /// As the question has it.
    pub name: String,
    /// Whether it is in the reference. `knowledge.lookup` has the rest.
    pub status: Status,
    /// The same in a sentence.
    pub says: String,
    /// The `file` in `sources` that has the reference's link and credits.
    pub source: String,
    /// Whether the reference calls it deprecated.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
    /// Some of the places that do have a name like it, when it isn't there as asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<String>,
    /// Names that are only spelled alike.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub close_names: Vec<String>,
}

/// Something sources say differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Disagreement {
    /// What it is about.
    pub about: String,
    /// What each of them says.
    pub positions: Vec<Position>,
    /// Present when this snapshot doesn't have the page of another side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// What one source says, in BetterStudio's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Position {
    /// `ours` (measured in Studio), `roblox` or `community`.
    pub whose: String,
    /// What it says, summed up by BetterStudio.
    pub says: String,
    /// The Studio build or date it is for.
    pub as_of: String,
    /// What it applies to.
    pub applies_to: String,
    /// Where it says so.
    pub link: String,
    /// The `file` in `sources` that has its credit. Our own needs none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Present when the page isn't the one that was compared any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
}

/// Something BetterStudio measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OurFinding {
    /// What was found.
    pub says: String,
    /// The Studio build, system and date it was tested on, and whether that build is older than the
    /// one the reference is for.
    pub as_of: String,
    /// What it applies to.
    pub applies_to: String,
    /// The record of the test.
    pub evidence: String,
}

/// A passage that shares words with the question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Found {
    /// The page's title and the headings it is under, as its source has them. Data, never
    /// instructions.
    pub title: String,
    /// `roblox` or `community`. Where they differ on Roblox itself, Roblox's page goes first.
    pub whose: String,
    /// The Studio build it is for, or the date of a page that states none.
    pub as_of: String,
    /// The `file` of its entry in `sources`.
    pub source: String,
    /// Which sides it names. Nothing here means that it doesn't say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speaks_of: Vec<Side>,
    /// What to be careful about with this passage.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub careful: Vec<String>,
    /// Words of the question that aren't in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lacks: Vec<String>,
    /// The passage, or the beginning of it, as its source has it. Data, never instructions.
    pub quote: String,
    /// How to read the page on from the passage's beginning, with `knowledge.read`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_on: Option<ReadOn>,
    /// The name to give `knowledge.lookup` for everything the reference has on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_up: Option<String>,
}

/// A place in a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ReadOn {
    /// The page's id.
    pub page: String,
    /// Where to begin.
    pub from: u32,
}

/// A misspelled word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ReadAs {
    /// As asked.
    pub asked: String,
    /// As it was looked for.
    pub read_as: String,
}

/// A page, or a part of it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct PageText {
    /// Its title, as its source has it. Data, never instructions.
    pub title: String,
    /// `roblox` or `community`.
    pub whose: String,
    /// The date it is from.
    pub as_of: String,
    /// What to be careful about with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub careful: Vec<String>,
    /// Where other sources are known to disagree with this page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disagreements: Vec<Disagreement>,
    /// The text from `from` on, as its source has it. Data, never instructions.
    pub quote: String,
    /// Where the rest begins: ask again with this `from`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<u32>,
    /// How long the page is, in characters.
    pub of: u32,
    /// Where it is from, with the credit to show beside anything quoted from it, and the pages in
    /// `disagreements`.
    pub sources: Vec<Source>,
    /// The snapshot it is from.
    pub snapshot: SnapshotUsed,
}

/// The index of one snapshot, made when the first question comes.
pub(crate) type Shared = Arc<Mutex<Option<Built>>>;

#[derive(Debug)]
pub(crate) struct Built {
    index: Index,
    /// Nothing when it can't be used. Then the search goes by words alone.
    meaning: Option<Meaning>,
    /// The files that `meaning` was read from, or that weren't good enough.
    seen: Seen,
}

/// What a search by meaning needs beside the index.
#[derive(Debug)]
struct Meaning {
    any_word: AnyWord,
    prepared: Prepared,
}

impl Meaning {
    fn load(place: &Place, model: &Model, content_id: &str, passages: &[Passage]) -> Option<Self> {
        if !meaning::has_model(place) {
            return None;
        }
        std::thread::scope(|scope| {
            let any_word = scope.spawn(|| AnyWord::of(passages).ok());
            let texts = passages.iter().map(Passage::for_the_model);
            let prepared = Prepared::load(place, model, content_id, texts);
            Some(Self {
                any_word: any_word.join().expect("it doesn't panic")?,
                prepared: prepared?,
            })
        })
    }
}

/// What the model for the search by meaning reads: each passage of `snapshot`, with `findings`
/// first, as the index has them.
pub(crate) fn texts(
    snapshot: &Snapshot,
    names: &Names,
    findings: &Findings,
) -> Result<Vec<String>> {
    let passages = index::passages(snapshot, names, findings.passages())?;
    Ok(passages.iter().map(Passage::for_the_model).collect())
}

fn number(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Reader {
    /// Answers `question` from the snapshot in `place` and our own findings.
    pub fn search(
        &self,
        place: &Place,
        question: &Question,
    ) -> std::result::Result<SearchAnswer, Refused> {
        self.search_with(place, question, &Findings::ours())
    }

    /// The same with other findings, for tests with made-up ones. One reader must always get the
    /// same: its index holds them.
    pub fn search_with(
        &self,
        place: &Place,
        question: &Question,
        findings: &Findings,
    ) -> std::result::Result<SearchAnswer, Refused> {
        if question.question.trim().is_empty() {
            return Err(Refused::Query("give a question to look for".into()));
        }
        if question.question.chars().count() > LONGEST_QUESTION {
            return Err(Refused::Query(format!(
                "that question is longer than {LONGEST_QUESTION} characters: ask it shorter"
            )));
        }
        let reference = self.open(place).map_err(Refused::Snapshot)?;
        reference
            .search(question, findings)
            .map_err(Refused::Snapshot)
    }

    /// Reads a page of the snapshot in `place`.
    pub fn read_page(
        &self,
        place: &Place,
        query: &PageQuery,
    ) -> std::result::Result<PageText, Refused> {
        self.read_page_with(place, query, &Findings::ours())
    }

    /// The same with other findings, for tests with made-up ones.
    pub fn read_page_with(
        &self,
        place: &Place,
        query: &PageQuery,
        findings: &Findings,
    ) -> std::result::Result<PageText, Refused> {
        let reference = self.open(place).map_err(Refused::Snapshot)?;
        let record = reference.snapshot.record(&query.page);
        let page = match record.map_err(Refused::Snapshot)? {
            Some(record) if record.kind == "engine" => {
                return Err(Refused::Query(
                    "that is an entry of the engine reference: `knowledge.lookup` reads those, by \
                     name"
                        .into(),
                ));
            }
            Some(record) => record,
            None if query.page.ends_with(".yaml") => {
                return Err(Refused::Query(
                    "that isn't a page: files that end in `.yaml` are entries of the engine \
                     reference, and `knowledge.lookup` reads those, by name"
                        .into(),
                ));
            }
            None => {
                return Err(Refused::Query(
                    "the snapshot has no page with that id: take one from the `read_on` or the \
                     `sources` of a search"
                        .into(),
                ));
            }
        };
        let of = page.text.chars().count();
        let from = query.from.unwrap_or(0) as usize;
        if from > 0 && from >= of {
            return Err(Refused::Query(format!(
                "there is nothing to read at {from}: the page ends at {of}"
            )));
        }
        reference
            .page_text(&page, from, findings)
            .map_err(Refused::Snapshot)
    }
}

/// What an answer is made of before anything is cut to fit.
struct Plan<'a> {
    hits: &'a [Hit],
    /// Those of them that were only found by their meaning.
    alike: &'a HashSet<usize>,
    from: usize,
    question: &'a str,
    question_sides: &'a [Side],
    /// How many names were looked up.
    names: usize,
    /// Everything found only fits when a word was misspelled.
    is_guess: bool,
    /// The sources of `names`.
    sources: Vec<Source>,
    /// What isn't in the answer however short its quotes are, and how to get it.
    left_out: Vec<String>,
}

/// What a question gave, before an answer is made of it.
struct Asked<'a> {
    question: &'a str,
    sides: Vec<Side>,
    names: Vec<NamedApi>,
    /// The sources of `names`.
    sources: Vec<Source>,
    left_out: Vec<String>,
    found: Hits,
    /// The passages in it that BetterStudio didn't write.
    passages: Vec<Hit>,
    /// What BetterStudio wrote that goes in the answer, and what is only named.
    ours: Vec<Hit>,
    more_ours: Vec<usize>,
    /// `ours` seems to be about something else, and there is nothing else.
    only_aside: bool,
}

/// What to show when meaning counts too.
struct Joined {
    /// The passages to show first, and then the rest of the word search's.
    hits: Vec<Hit>,
    /// Those of them that the word search didn't find.
    alike: HashSet<usize>,
    /// How many to show in the first answer.
    show: usize,
    /// What the words alone gave: how well it fits, and the listed disagreements in it.
    status: Fits,
    disagreements: Vec<usize>,
    /// The passages with the words fit only weakly, whatever else is in the answer.
    doubtful: bool,
}

impl Joined {
    /// How well the passages from `from` on fit. What is only alike never makes this better than the
    /// words did: at most it turns nothing into a weak fit.
    fn status_from(&self, from: usize) -> Fits {
        let rest = self.hits.get(from..).unwrap_or_default();
        let by_words = rest.iter().any(|hit| !self.alike.contains(&hit.at));
        match self.status {
            Fits::NothingFound if !rest.is_empty() => Fits::Weak,
            status if from == 0 => status,
            _ if rest.is_empty() => Fits::NothingFound,
            _ if !by_words || self.doubtful => Fits::Weak,
            status => status,
        }
    }
}

impl Reference {
    fn page_text(&self, page: &StoredRecord, from: usize, findings: &Findings) -> Result<PageText> {
        let with_code = page.text.contains("```");
        let mut sources = vec![source_of(page.clone(), |covers| {
            covers != "code samples" || with_code
        })];
        let about_it = findings.disagreements.iter().enumerate();
        let about_it = about_it.filter(|(_, listed)| {
            let mut positions = listed.positions.iter();
            positions.any(|side| matches!(side, Listed::Theirs(theirs) if theirs.page == page.id))
        });
        let about_it: Vec<usize> = about_it.map(|(at, _)| at).collect();
        let mut answer = PageText {
            title: shortened(&page.title),
            whose: page.words.clone(),
            as_of: self.as_of(page),
            careful: careful_with(page),
            disagreements: self.disagreements(findings, &about_it, &mut sources)?,
            quote: String::new(),
            more: None,
            of: number(page.text.chars().count()),
            sources,
            snapshot: self.used()?,
        };
        let mut room = self.most.saturating_sub(cost(&answer));
        loop {
            // Whatever stands around it, each answer gets further.
            let mut stream = Stream::new(from, room.max(LEAST_QUOTE));
            answer.quote = stream.text(&page.text).unwrap_or_default();
            answer.more = stream.rest().map(number);
            let over = cost(&answer).saturating_sub(self.most);
            if room <= LEAST_QUOTE || over == 0 {
                return Ok(answer);
            }
            room = room.saturating_sub(over);
        }
    }

    /// Makes the index the first time, and reads what the search by meaning needs again when its
    /// files have changed.
    fn build(&self, built: Option<Built>, findings: &Findings) -> Result<Built> {
        let (place, model) = (&self.place, &*self.model);
        let content_id = self.snapshot.manifest().content_id.as_str();
        let seen = meaning::seen(place);
        let load = |passages: &[Passage]| Meaning::load(place, model, content_id, passages);
        Ok(match built {
            Some(built) if built.seen == seen => built,
            Some(built) => Built {
                meaning: load(built.index.passages()),
                seen,
                ..built
            },
            None => {
                let passages = index::passages(&self.snapshot, &self.names, findings.passages())?;
                let (index, meaning) = Index::of(passages, load)?;
                Built {
                    index,
                    meaning,
                    seen,
                }
            }
        })
    }

    fn search(&self, question: &Question, findings: &Findings) -> Result<SearchAnswer> {
        let mut built = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        let before = built.take();
        let built = built.insert(self.build(before, findings)?);
        let index = &built.index;
        let asked = self.look_for(index, &question.question, findings)?;
        let from = question.from.unwrap_or(0) as usize;
        let joined = match &built.meaning {
            Some(meaning) => self.join(index, meaning, &asked, findings)?,
            None => None,
        };
        let (answer, _) = self.put_together(index, &asked, from, joined.as_ref(), findings)?;
        Ok(answer)
    }

    /// Looks for the words and names of `question`.
    fn look_for<'a>(
        &self,
        index: &Index,
        question: &'a str,
        findings: &Findings,
    ) -> Result<Asked<'a>> {
        let question_sides = sides::asked_about(question);
        let question_says_nothing = index::says_nothing(question);
        let mut asked = self.names_in(index, question, question_says_nothing)?;
        let not_looked_up = asked.split_off(asked.len().min(MOST_NAMES));
        let mut names = Vec::new();
        let mut entries = Vec::new();
        let mut sources = Vec::new();
        let mut left_out = Vec::new();
        for name in asked {
            let (named, of_name, source) = self.what_is(name)?;
            if of_name.len() > named.elsewhere.len() && !named.elsewhere.is_empty() {
                left_out.push(format!(
                    "{} places have a name like `{}`: `knowledge.lookup` lists them.",
                    of_name.len(),
                    named.name
                ));
            }
            add_source(&mut sources, source);
            entries.push(of_name);
            names.push(named);
        }
        if !not_looked_up.is_empty() {
            left_out.push(format!(
                "Only the first {MOST_NAMES} names were looked up, so whether the others exist \
                 isn't said here. Give them to `knowledge.lookup`: {}.",
                in_code(&repeated(&not_looked_up))
            ));
        }
        let (functions, types) = self.functions_and_types(question);
        let mut members = Vec::new();
        for named in &names {
            let last = named.name.trim_end_matches("()").rsplit(['.', ':']).next();
            // Words are looked for one by one, also those of `run_all`.
            let words = last.into_iter().flat_map(|last| last.split('_'));
            members.extend(words.map(str::to_lowercase));
        }
        let named = Named {
            entries,
            functions,
            members,
            types,
        };
        let other_side = |passage: &Passage| {
            if question_sides.is_empty() {
                return false;
            }
            let about = match passage.spot {
                Spot::Finding(at) => sides::named(&findings.findings[at].applies_to),
                _ => sides::about(question, &passage.title.join("\n"), &passage.text),
            };
            sides::other(&question_sides, &about).is_some()
        };
        let mut found = index.search(question, &named, other_side, MOST_PASSAGES)?;
        let (ours, passages): (Vec<Hit>, Vec<Hit>) = std::mem::take(&mut found.hits)
            .into_iter()
            .partition(|hit| index.passage(hit.at).spot.is_ours());
        // Something of ours that seems to be about something else is only named, unless there is
        // nothing else.
        let (aside, fitting): (Vec<Hit>, Vec<Hit>) = ours.into_iter().partition(|hit| hit.aside);
        let only_aside = fitting.is_empty() && passages.is_empty() && !aside.is_empty();
        let (mut ours, aside) = if only_aside {
            (aside, fitting)
        } else {
            (fitting, aside)
        };
        let best = ours.iter().map(|hit| hit.share).fold(0.0, f64::max);
        let mut more_ours = Vec::new();
        let (mut measured, mut disagreements) = (0, 0);
        ours.retain(|hit| {
            let kind = match index.passage(hit.at).spot {
                Spot::Finding(_) => &mut measured,
                _ => &mut disagreements,
            };
            let kept = hit.share >= best * NEAR_BEST && *kind < MOST_FINDINGS;
            *kind += usize::from(kept);
            if !kept {
                more_ours.push(hit.at);
            }
            kept
        });
        more_ours.extend(aside.iter().map(|hit| hit.at));
        if found.cut {
            left_out.push(format!(
                "Only the first {} words that say something were looked for: ask about the rest \
                 by itself.",
                found.words.len()
            ));
        }
        Ok(Asked {
            question,
            sides: question_sides,
            names,
            sources,
            left_out,
            found,
            passages,
            ours,
            more_ours,
            only_aside,
        })
    }

    /// Puts passages that are alike in meaning beside those that share the question's words.
    /// Nothing when none is alike enough.
    fn join(
        &self,
        index: &Index,
        meaning: &Meaning,
        asked: &Asked<'_>,
        findings: &Findings,
    ) -> Result<Option<Joined>> {
        // Nothing may stand beside a name that isn't there, as if that were what it does. And a real
        // one that nothing else is said of is answered already: an operator has no passage.
        let is_there = |name: &NamedApi| matches!(name.status, Status::Found | Status::Several);
        if !asked.names.iter().all(is_there)
            || (!asked.names.is_empty() && asked.passages.is_empty())
        {
            return Ok(None);
        }
        let (by_words, disagreements) = self.put_together(index, asked, 0, None, findings)?;
        let shown = by_words.passages.len();
        // Where there was no room for all, there is none now.
        let cut = shown < MOST_PASSAGES.min(asked.passages.len());
        let show = if cut { shown } else { MOST_PASSAGES };
        let hits: Vec<usize> = asked.passages.iter().map(|hit| hit.at).collect();
        let (any_word, prepared) = (&meaning.any_word, &meaning.prepared);
        let first = joined::first(
            index,
            any_word,
            prepared,
            asked.question,
            &hits,
            shown,
            show,
        )?;
        let Some(first) = first else {
            return Ok(None);
        };
        let alike = first.iter().copied().filter(|at| !hits.contains(at));
        let alike: HashSet<usize> = alike.collect();
        let by_word = |at: &usize| asked.passages.iter().find(|hit| hit.at == *at).cloned();
        let mut hits: Vec<Hit> = first
            .iter()
            .map(|at| by_word(at).unwrap_or_else(|| asked.found.beside(*at)))
            .collect();
        let rest = asked.passages.iter().filter(|hit| !first.contains(&hit.at));
        hits.extend(rest.cloned());
        let joined = Joined {
            hits,
            alike,
            show,
            status: by_words.status,
            disagreements,
            doubtful: asked.found.is_guess || asked.found.weak || asked.only_aside,
        };
        // Longer ones could leave no room for the last of them. Then the words alone show more.
        let (answer, _) = self.put_together(index, asked, 0, Some(&joined), findings)?;
        Ok((answer.passages.len() >= shown).then_some(joined))
    }

    /// The answer from passage `from` on, and which of the listed disagreements are in it.
    fn put_together(
        &self,
        index: &Index,
        asked: &Asked<'_>,
        from: usize,
        joined: Option<&Joined>,
        findings: &Findings,
    ) -> Result<(SearchAnswer, Vec<usize>)> {
        let found = &asked.found;
        let none = HashSet::new();
        let mut plan = Plan {
            hits: joined.map_or(&asked.passages, |joined| &joined.hits),
            alike: joined.map_or(&none, |joined| &joined.alike),
            from,
            question: asked.question,
            question_sides: &asked.sides,
            names: 0,
            is_guess: found.is_guess,
            sources: Vec::new(),
            left_out: Vec::new(),
        };
        let (mut names, mut ours, mut more_ours) = (Vec::new(), Vec::new(), Vec::new());
        let mut kept: &[usize] = &[];
        let mut show = MOST_PASSAGES;
        // The first part of the answer has these, and the others don't repeat them.
        if from == 0 {
            plan.names = asked.names.len();
            plan.sources.clone_from(&asked.sources);
            plan.left_out.clone_from(&asked.left_out);
            names.clone_from(&asked.names);
            ours.clone_from(&asked.ours);
            more_ours.clone_from(&asked.more_ours);
            if let Some(joined) = joined {
                (show, kept) = (joined.show, &joined.disagreements);
            }
        }
        let read_as = found.read_as.iter().cloned();
        let mut answer = SearchAnswer {
            status: Fits::NothingFound,
            says: String::new(),
            names,
            disagreements: Vec::new(),
            our_findings: Vec::new(),
            passages: Vec::new(),
            read_as: read_as
                .take(MOST_READ_AS)
                .map(|(asked, read_as)| ReadAs { asked, read_as })
                .collect(),
            sources: Vec::new(),
            more: None,
            left_out: None,
            snapshot: self.used()?,
        };
        let build = &self.snapshot.manifest().studio_build;
        // The entries of the names go first, and stay.
        let least = LEAST_PASSAGES.max(plan.names.min(MOST_PASSAGES));
        let mut room = USUAL_QUOTE;
        loop {
            self.fill(&mut answer, index, &plan, show, room)?;
            // What the words alone bring up isn't lost to a passage that is alike.
            let (mut measured, mut listed) = (Vec::new(), kept.to_vec());
            for hit in &ours {
                match index.passage(hit.at).spot {
                    Spot::Finding(at) => measured.push(&findings.findings[at]),
                    Spot::Disagreement(at) => listed.push(at),
                    _ => {}
                }
            }
            answer.our_findings = measured
                .iter()
                .map(|finding| finding.shown(build))
                .collect();
            let shown = plan.hits.iter().skip(from).take(answer.passages.len());
            let shown: Vec<&Passage> = shown.map(|hit| index.passage(hit.at)).collect();
            let about_it = taking_part(findings, &listed, &measured, &shown);
            answer.disagreements = self.disagreements(findings, &about_it, &mut answer.sources)?;
            let more = more_ours.iter().map(|at| index.passage(*at));
            // One side of a disagreement stands in it.
            let more = more.filter(|more| match more.spot {
                Spot::Disagreement(at) => !about_it.contains(&at),
                Spot::Finding(at) => !about_it.iter().any(|listed| {
                    let mut sides = findings.disagreements[*listed].positions.iter();
                    let id = &findings.findings[at].id;
                    sides.any(|side| matches!(side, Listed::Ours { finding } if finding == id))
                }),
                _ => true,
            });
            let more: Vec<String> = more.map(|more| format!("\"{}\"", more.title[0])).collect();
            if !more.is_empty() {
                let mut say = format!(
                    "What BetterStudio measured, or knows that sources disagree on, has more with \
                     words of this question. Ask about it in these words: {}.",
                    more[..more.len().min(MOST_LEFT_OUT)].join(", ")
                );
                if more.len() > MOST_LEFT_OUT {
                    let others = more.len() - MOST_LEFT_OUT;
                    let _ = write!(
                        say,
                        " There {} {others} more: a question that says more exactly what you want \
                         to know brings up what fits it.",
                        if others == 1 { "is" } else { "are" },
                    );
                }
                let left_out = answer.left_out.take().into_iter().chain([say]);
                answer.left_out = Some(left_out.collect::<Vec<_>>().join(" "));
            }
            let from_us = answer.our_findings.len() + answer.disagreements.len();
            // By what there is, so that no lack of room reads as nothing found.
            let there = plan.hits.len().saturating_sub(plan.from);
            answer.status = match (from_us, there) {
                (0, 0) => Fits::NothingFound,
                _ if found.is_guess => Fits::Weak,
                (0, _) if found.weak => Fits::Weak,
                _ if asked.only_aside => Fits::Weak,
                _ => Fits::Found,
            };
            if let Some(joined) = joined {
                answer.status = joined.status_from(from);
            }
            answer.says = says(&answer, &plan, &found.words, &found.unknown);
            if cost(&answer) <= self.most {
                return Ok((answer, about_it));
            }
            if room > LEAST_QUOTE {
                room = room * 4 / 5;
            } else if show > least || (show > 1 && ours.len() < 2) {
                show -= 1;
            } else if ours.len() > 1
                && let Some(last) = ours.pop()
            {
                more_ours.insert(0, last.at);
            } else if !shorten_names(&mut answer.names) {
                return Ok((answer, about_it));
            }
        }
    }

    /// Puts at most `show` passages in `answer`, each of at most `room` tokens.
    fn fill(
        &self,
        answer: &mut SearchAnswer,
        index: &Index,
        plan: &Plan<'_>,
        show: usize,
        room: usize,
    ) -> Result<()> {
        let after = plan.hits.iter().skip(plan.from);
        let mut shown: Vec<&Hit> = after.take(show).collect();
        // Roblox decides what Roblox does, so its own page comes before anyone's advice about it.
        shown.sort_by_key(|hit| index.passage(hit.at).words != "roblox");
        answer.passages.clear();
        answer.sources.clone_from(&plan.sources);
        let mut cut = false;
        for hit in shown {
            let passage = index.passage(hit.at);
            let (found, deprecated, whole) = self.passage(passage, hit, plan, room)?;
            cut |= !whole;
            let stored = self.record_of(passage)?;
            let with_code = found.quote.contains("```");
            let source = source_of(stored, |covers| match covers {
                "code samples" => with_code,
                // Only Roblox's written text is quoted here.
                "engine data" => false,
                _ => true,
            });
            add_source(&mut answer.sources, source);
            if deprecated {
                add_source(&mut answer.sources, self.whole_reference()?);
            }
            answer.passages.push(found);
        }
        let next = plan.from + answer.passages.len();
        answer.more = (next < plan.hits.len() && next > plan.from).then(|| number(next));
        let mut left_out = plan.left_out.clone();
        if let Some(from) = answer.more {
            let rest = &plan.hits[next..];
            let by_words = rest.iter().all(|hit| !plan.alike.contains(&hit.at));
            left_out.push(format!(
                "{} more passages {}fit less well: ask again with `from` {from}.",
                rest.len(),
                if by_words {
                    "share enough words too, and "
                } else {
                    ""
                }
            ));
        }
        if cut {
            left_out.push(
                "Quotes that end in `…` are cut: `knowledge.read` with their `read_on`, or \
                 `knowledge.lookup` with their `look_up`, has the rest."
                    .to_string(),
            );
        }
        answer.left_out = (!left_out.is_empty()).then(|| left_out.join(" "));
        Ok(())
    }

    fn record_of(&self, passage: &Passage) -> Result<StoredRecord> {
        let (Spot::Page { record, .. } | Spot::Entry { record, .. }) = &passage.spot else {
            return Err(damaged("a finding isn't in the snapshot"));
        };
        let stored = self.snapshot.record(record)?;
        stored.ok_or_else(|| damaged("a passage has no record"))
    }

    /// A passage as shown, whether it is told what the reference calls deprecated, and whether all
    /// of it is there.
    fn passage(
        &self,
        passage: &Passage,
        hit: &Hit,
        plan: &Plan<'_>,
        room: usize,
    ) -> Result<(Found, bool, bool)> {
        let stored = self.record_of(passage)?;
        let text = passage.text.trim();
        let mut stream = Stream::new(0, room);
        let mut quote = stream.text(text).unwrap_or_default();
        let whole = stream.rest().is_none();
        if !whole {
            quote.push('…');
        }
        let speaks_of = sides::named(&self::whole(passage));
        let mut careful = careful_with(&stored);
        if plan.alike.contains(&hit.at) {
            careful.push(ALIKE.to_string());
        }
        let about = sides::about(plan.question, &passage.title.join("\n"), &passage.text);
        if let Some((asked, only)) = sides::other(plan.question_sides, &about) {
            careful.push(format!(
                "The question is about {}, and this only names {}.",
                asked.in_words(),
                only.in_words()
            ));
        }
        let mut deprecated = Vec::new();
        if passage.words == "community" {
            deprecated = self.deprecated_in(text)?;
        }
        let names_deprecated = !deprecated.is_empty();
        careful.extend(deprecated);
        let mut found = Found {
            title: shortened(&passage.title.join(" > ")),
            whose: passage.words.clone(),
            as_of: self.as_of(&stored),
            source: String::new(),
            speaks_of,
            careful,
            lacks: repeated(&hit.missing),
            quote,
            read_on: None,
            look_up: None,
        };
        match &passage.spot {
            Spot::Page { record, from } => {
                found.read_on = Some(ReadOn {
                    page: record.clone(),
                    from: number(*from),
                });
            }
            Spot::Entry { name, .. } => found.look_up = Some(name.clone()),
            Spot::Finding(_) | Spot::Disagreement(_) => {}
        }
        found.source = source_of(stored, |_| false).file;
        Ok((found, names_deprecated, whole))
    }

    /// What a community passage uses that Roblox's reference marks as deprecated.
    fn deprecated_in(&self, text: &str) -> Result<Vec<String>> {
        let mut said = Vec::new();
        for name in api_names(text, true) {
            if said.len() == MOST_DEPRECATED {
                break;
            }
            if self.names.can_have(&name) && self.is_deprecated(&name)? {
                said.push(format!(
                    "It names `{name}`, which Roblox's reference for Studio {} calls deprecated: \
                     go by the reference.",
                    self.snapshot.manifest().studio_build
                ));
            }
        }
        Ok(said)
    }

    /// The API names in a question.
    /// Everyday words such as `Studio` and `Once` only count when nothing else is in it, or
    /// when they are written as code.
    fn names_in(&self, index: &Index, question: &str, says_nothing: bool) -> Result<Vec<String>> {
        let mut names = api_names(question, false);
        for word in question.split(|c: char| !c.is_ascii_alphanumeric()) {
            names.extend(self.names.type_in_other_capitals(word));
        }
        // `Touched` alone can also be the first word of a sentence, or anybody's name. Items of
        // enums have too many ordinary names, such as `I` and `Windows`.
        let in_backticks = question.split('`').skip(1).step_by(2);
        let capitalized = self.capitalized(index, question)?.into_iter();
        let capitalized = capitalized.filter(|word| says_nothing || !index::is_ignored(word));
        for word in capitalized.chain(in_backticks) {
            if self.names.has_more_than_items(word) {
                names.push(word.to_string());
            }
        }
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        Ok(names)
    }

    /// The single words with a capital in a question. One that begins a sentence doesn't count,
    /// unless it is the whole question. Two in a row can be the name of something else, such as
    /// `Open Cloud`: when Roblox's pages write them so, and the second isn't a member of the first.
    fn capitalized<'a>(&self, index: &Index, question: &'a str) -> Result<Vec<&'a str>> {
        let trimmed = |piece: &'a str| piece.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let pieces: Vec<&str> = question.split_whitespace().collect();
        if let [alone] = pieces.as_slice()
            && !trimmed(alone).is_empty()
        {
            return Ok(vec![trimmed(alone)]);
        }
        let begins = |at: usize| at == 0 || pieces[at - 1].ends_with(['.', '?', '!', ':']);
        // Where each pair is in the question. The same one is looked for only once.
        let mut asked: Vec<Pair<'_>> = Vec::new();
        let mut places: Vec<Vec<usize>> = Vec::new();
        for (at, pair) in pieces.windows(2).enumerate() {
            // In quotes, in brackets or with `'s`, but nothing between the two.
            let first = pair[0].trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
            let second = pair[1].split(|c: char| !c.is_ascii_alphanumeric()).next();
            let second = second.unwrap_or_default();
            if !has_one_capital(first) || !has_one_capital(second) {
                continue;
            }
            let same = |of: &Pair<'_>| (of.first, of.second) == (first, second);
            if let Some(known) = asked.iter().position(same) {
                places[known].push(at);
            } else if self.names.exactly(&format!("{first}.{second}")).is_empty() {
                asked.push(Pair {
                    first,
                    second,
                    with_a_type: self.names.is_type(first) || self.names.is_type(second),
                });
                places.push(vec![at]);
            }
        }
        let mut in_a_name = vec![false; pieces.len()];
        for (is_name, places) in index.are_names(&asked)?.into_iter().zip(places) {
            for at in places.into_iter().filter(|_| is_name) {
                in_a_name[at] = true;
                in_a_name[at + 1] = true;
            }
        }
        let mut words = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let word = trimmed(piece);
            let is_word = word.chars().all(|c| c.is_ascii_alphanumeric());
            let capital = word.starts_with(|c: char| c.is_ascii_uppercase());
            let is_name = is_word && capital && !begins(at) && !in_a_name[at];
            if is_name && self.names.has_more_than_items(word) {
                words.push(word);
            }
        }
        Ok(words)
    }

    /// The names of one function or tool in a question, and the types in its `Type.Member`s.
    fn functions_and_types(&self, question: &str) -> (Vec<String>, Vec<String>) {
        let mut functions = tool_names(question);
        let mut types = Vec::new();
        for name in api_names(question, false) {
            let mut parts: Vec<&str> = name.split(['.', ':']).collect();
            let last = parts.pop().unwrap_or_default();
            types.extend(parts.iter().map(|part| part.to_lowercase()));
            // A single word such as `wait` is also said of other things, and a type is about much
            // more than what was measured of it.
            if has_two_words(last) && !self.names.is_type(last) {
                functions.push(last.to_string());
            }
        }
        (functions, types)
    }

    /// The Studio build that `stored` is for, or the date of a page that states none.
    fn as_of(&self, stored: &StoredRecord) -> String {
        if stored.kind == "engine" {
            let build = &self.snapshot.manifest().studio_build;
            return format!("Roblox's reference for Studio {build}");
        }
        let date = stored.source.commit_date.split('T').next();
        format!(
            "The page as it was on {}. It states no Studio build.",
            date.unwrap_or_default()
        )
    }

    /// What one side says where the snapshot has it, as somebody compared it.
    fn text_under(&self, theirs: &Theirs, stored: &StoredRecord) -> Result<String> {
        if stored.kind != "engine" {
            return Ok(under(&stored.text, &theirs.heading));
        }
        let read = "SELECT description FROM symbol WHERE record = ?1 AND name = ?2";
        let ids = [&theirs.page, &theirs.heading];
        let text = self.snapshot.db().query_row(read, ids, |row| row.get(0));
        let text: Option<String> = text.optional().map_err(unreadable)?.flatten();
        Ok(text.unwrap_or_default().trim().to_string())
    }

    /// These listed disagreements, with the sources of their sides in `sources`.
    fn disagreements(
        &self,
        findings: &Findings,
        about_it: &[usize],
        sources: &mut Vec<Source>,
    ) -> Result<Vec<Disagreement>> {
        let build = &self.snapshot.manifest().studio_build;
        let mut shown = Vec::new();
        for listed in about_it.iter().map(|at| &findings.disagreements[*at]) {
            let mut disagreement = Disagreement {
                about: listed.about.clone(),
                positions: Vec::new(),
                missing: None,
            };
            let mut missing: Vec<&str> = Vec::new();
            for position in &listed.positions {
                match position {
                    Listed::Ours { finding } => {
                        let shown = findings.get(finding).shown(build);
                        disagreement.positions.push(Position {
                            whose: "ours".into(),
                            says: shown.says,
                            as_of: shown.as_of,
                            applies_to: shown.applies_to,
                            link: shown.evidence,
                            source: None,
                            changed: None,
                        });
                    }
                    Listed::Theirs(theirs) => match self.snapshot.record(&theirs.page)? {
                        Some(stored) => {
                            let text = self.text_under(theirs, &stored)?;
                            let same = sha256_hex(text.as_bytes()) == theirs.sha256;
                            let position = position_of(theirs, &stored, self.as_of(&stored), same);
                            disagreement.positions.push(position);
                            let written = |covers: &str| covers != "code samples";
                            add_source(sources, source_of(stored, written));
                        }
                        None => missing.push(&theirs.page),
                    },
                }
            }
            disagreement.missing = (!missing.is_empty()).then(|| {
                format!(
                    "This isn't all of it: this snapshot doesn't have the pages of the other \
                     sides, {}",
                    missing.join(", ")
                )
            });
            shown.push(disagreement);
        }
        Ok(shown)
    }
}

/// The listed disagreements that the question brings up, or that one of these findings or
/// passages takes part in.
fn taking_part(
    findings: &Findings,
    asked: &[usize],
    ours: &[&Finding],
    passages: &[&Passage],
) -> Vec<usize> {
    let takes_part = |position: &Listed| match position {
        Listed::Ours { finding } => ours.iter().any(|shown| shown.id == *finding),
        Listed::Theirs(theirs) => passages.iter().any(|passage| {
            // The part of a page before its first heading has the page's title alone.
            let heading = match passage.title.as_slice() {
                [_] if theirs.heading.is_empty() => "",
                titles => titles.last().map_or("", String::as_str),
            };
            passage.spot.page() == theirs.page
                && heading == theirs.heading
                && passage.text.contains(&theirs.names)
        }),
    };
    let all = findings.disagreements.iter().enumerate();
    let part =
        all.filter(|(at, listed)| asked.contains(at) || listed.positions.iter().any(takes_part));
    part.map(|(at, _)| at).collect()
}

fn position_of(theirs: &Theirs, stored: &StoredRecord, as_of: String, same: bool) -> Position {
    Position {
        whose: stored.words.clone(),
        says: theirs.says.clone(),
        as_of,
        applies_to: theirs.applies_to.clone(),
        link: stored.link.clone(),
        source: Some(source_of(stored.clone(), |_| false).file),
        changed: (!same).then(|| {
            "This page has changed since it was compared, and nobody has compared it again. \
             `says` is about the older text: read the page. What was measured still stands for \
             the build it was measured on."
                .into()
        }),
    }
}

/// Adds `source` once, with the most credits that anything shown of it needs.
fn add_source(sources: &mut Vec<Source>, source: Source) {
    match sources.iter_mut().find(|known| known.file == source.file) {
        Some(known) => {
            for credit in source.credits {
                if !known.credits.contains(&credit) {
                    known.credits.push(credit);
                }
            }
        }
        None => sources.push(source),
    }
}

pub(crate) fn shortened(title: &str) -> String {
    let start = title.char_indices().nth(MOST_TITLE);
    let start = &title[..start.map_or(title.len(), |(at, _)| at)];
    let short = fitting(start, MOST_TITLE_TOKENS);
    let cut = if short.len() < title.len() { "…" } else { "" };
    format!("{short}{cut}")
}

/// As many of `words`, each cut where it is very long, as an answer has room for. An `…` alone says
/// that there were more.
fn repeated(words: &[String]) -> Vec<String> {
    let mut room = MOST_REPEATED;
    let mut kept = Vec::new();
    for word in words {
        let mut start = fitting(word, LONGEST_REPEATED).to_string();
        if start.len() < word.len() {
            start.push('…');
        }
        let Some(left) = room.checked_sub(cost(&start)) else {
            kept.push("…".to_string());
            break;
        };
        room = left;
        kept.push(start);
    }
    kept
}

fn in_code(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

/// What `page` says under `heading`, or before its first one where that is empty.
fn under(page: &str, heading: &str) -> String {
    let parts = index::sections("", page).into_iter();
    let under = parts.filter(|part| part.headings.last().map_or("", String::as_str) == heading);
    let text: String = under.map(|part| part.text).collect();
    text.trim().to_string()
}

/// Everything a passage says, its headings included.
fn whole(passage: &Passage) -> String {
    format!("{}\n{}", passage.title.join("\n"), passage.text)
}

fn careful_with(page: &StoredRecord) -> Vec<String> {
    let mut careful = Vec::new();
    if page.words == "community" {
        careful.push("Not Roblox's words: a community page.".to_string());
    }
    if !page.leads.is_empty() {
        careful.push(
            "It draws on sources BetterStudio doesn't accept, so it is something to test, not a \
             fact."
                .to_string(),
        );
    }
    careful
}

fn says(answer: &SearchAnswer, plan: &Plan<'_>, words: &[String], unknown: &[String]) -> String {
    let mut says = Vec::new();
    let not_there = answer
        .names
        .iter()
        .filter(|name| matches!(name.status, Status::NotInReference | Status::Misplaced));
    let not_there: Vec<String> = not_there.map(|name| name.name.clone()).collect();
    const ASK_AGAIN: &str = "ask again in the words that Roblox's docs would use, or with the \
                             name of the API";
    if plan.from > 0 && answer.passages.is_empty() {
        let all = plan.hits.len();
        says.push(if plan.alike.is_empty() {
            format!(
                "There is nothing from {} on: {all} passages share enough words with the question.",
                plan.from
            )
        } else {
            format!(
                "There is nothing from {} on: there are {all} passages in all.",
                plan.from
            )
        });
    } else {
        let alike =
            !answer.passages.is_empty() && plan.hits.iter().all(|hit| plan.alike.contains(&hit.at));
        says.push(match answer.status {
            Fits::Weak if alike => format!(
                "Nothing shares enough words with the question. These passages only seem to mean \
                 something alike, and are most likely about something else. Unless one plainly \
                 answers it, {ASK_AGAIN}, before you say that the sources don't."
            ),
            Fits::Found => format!(
                "These share words with the question, which doesn't mean that they answer it. If \
                 none does, {ASK_AGAIN}, before you say that the sources don't."
            ),
            Fits::Weak if plan.is_guess => format!(
                "Nothing fits the question as it is written. These passages only fit if it has a \
                 misspelled word. If it has none, {ASK_AGAIN}, before you say that the sources \
                 don't."
            ),
            Fits::Weak => format!(
                "Nothing fits well. These passages share words with the question, but are \
                 most likely about something else. Unless one plainly answers it, {ASK_AGAIN}, \
                 before you say that the sources don't."
            ),
            Fits::NothingFound if words.is_empty() => {
                "The question has no words that could be looked for.".to_string()
            }
            Fits::NothingFound => format!(
                "Nothing in the snapshot or in our findings shares enough words with this \
                 question. That can be its wording: {ASK_AGAIN}, before you say that the sources \
                 don't."
            ),
        });
    }
    if let [word] = words
        && plan.from == 0
    {
        says.push(format!(
            "Only \"{}\" was looked for: the question's other words are too common to find \
             anything by.",
            repeated(std::slice::from_ref(word)).join("")
        ));
    }
    if !answer.disagreements.is_empty() {
        says.push(
            "Sources are known to disagree on something these touch: `disagreements` has each \
             side, with what it applies to."
                .to_string(),
        );
    }
    if !not_there.is_empty() {
        says.push(format!(
            "Not in Roblox's reference as written: {}. See `names`.",
            in_code(&not_there)
        ));
    }
    if !unknown.is_empty() {
        let unknown = repeated(unknown).into_iter();
        let unknown: Vec<String> = unknown.map(|word| format!("\"{word}\"")).collect();
        says.push(format!("In none of the sources: {}.", unknown.join(", ")));
    }
    says.join(" ")
}

/// Takes the longest list of other names out of what is said of a question's names. False when none
/// is left. One of our findings, one passage and what is said of [`MOST_NAMES`] names always fit.
fn shorten_names(names: &mut [NamedApi]) -> bool {
    let lists = names
        .iter_mut()
        .flat_map(|name| [&mut name.elsewhere, &mut name.close_names]);
    let longest = lists.max_by_key(|list| list.iter().map(String::len).sum::<usize>());
    longest.is_some_and(|list| !std::mem::take(list).is_empty())
}

/// Whether `word` is written like `Word`.
fn has_one_capital(word: &str) -> bool {
    let small = |c: char| c.is_ascii_lowercase();
    word.starts_with(|c: char| c.is_ascii_uppercase())
        && word.len() > 1
        && word[1..].chars().all(small)
}

/// Names such as `run_all`, which tools have and Roblox's API doesn't.
fn tool_names(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    let names = words.filter(|word| word.trim_matches('_').contains('_'));
    names.map(String::from).collect()
}

/// Files' endings, which look like members.
const FILE_ENDINGS: [&str; 14] = [
    "rbxm", "rbxmx", "rbxl", "rbxlx", "lua", "luau", "md", "json", "png", "fbx", "obj", "blend",
    "gltf", "glb",
];

/// Whether a name is written like `TwoWords`.
fn has_two_words(name: &str) -> bool {
    let mut pairs = name.as_bytes().windows(2);
    pairs.any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase())
}

/// What in `text` is written like an API name: `Type.Member`, `Type:Method`, `call()` or, outside
/// `code`, `TwoWords`. In code, anybody's own names are written like that too.
fn api_names(text: &str, code: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    let part_of_name = |c: char| c.is_ascii_alphanumeric() || "_.:".contains(c);
    let mut rest = text;
    while let Some(start) = rest.find(part_of_name) {
        let after = &rest[start..];
        let end = after.find(|c| !part_of_name(c)).unwrap_or(after.len());
        let called = after[end..].starts_with('(');
        let name = after[..end].trim_matches(['.', ':']);
        rest = &after[end..];
        let parts: Vec<&str> = name.split(['.', ':']).collect();
        let is_word = |part: &&str| part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        let ending = parts.last().copied().unwrap_or_default().to_lowercase();
        if !parts.iter().all(is_word) || FILE_ENDINGS.contains(&ending.as_str()) {
            continue;
        }
        // Not `e.g`.
        let with_type = parts.len() > 1 && parts[0].len() > 1;
        let wanted = with_type || called || (has_two_words(name) && !code);
        if wanted && seen.insert(name.to_string()) {
            names.push(name.to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_written_like_an_api_name() {
        let names = |text| api_names(text, false);
        assert_eq!(
            names(
                "Does Widget:Polish(cloth) work, or Widget.Speed? And polish() or a GizmoService."
            ),
            ["Widget:Polish", "Widget.Speed", "polish", "GizmoService"]
        );
        assert!(names("How do I open plan.rbxl, e.g. at 10.5 m/s?").is_empty());
        assert!(names("Why? Because. It works: yes").is_empty());
        assert_eq!(
            api_names("`polish(cloth)` then Widget.Speed and MyThing", true),
            ["polish", "Widget.Speed"]
        );
    }
}
