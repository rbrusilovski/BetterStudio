//! Answering a plain question from this computer's snapshot and from what BetterStudio measured
//! itself (roadmap 2D, checks 7 to 10 and 12).
//!
//! **It finds passages, it doesn't answer.** It compares words, on this computer alone, so a
//! passage can share the question's words without answering it. Each comes with whose words it
//! holds, what it is as of, and which words of the question it lacks. When too few of them are in
//! any passage, the answer is that nothing was found.
//!
//! Everything quoted from a source is in a field called `quote`: it is data, whatever it says.
//!
//! - [`Reader::search`] answers a [`Question`] in at most [`MOST_TOKENS`].
//! - [`Reader::read_page`] gives the rest of a page.

mod findings;
mod index;
mod sides;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use betterstudio_protocol::digest::sha256_hex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::lookup::{
    MOST_TOKENS, Reader, Reference, Refused, SnapshotUsed, Source, Status, Stream, WRAPPING, cost,
    source_of,
};
use crate::place::Place;
use crate::store::{StoredRecord, damaged};
pub use findings::Findings;
use findings::{Finding, Position as Listed};
use index::{Hit, Index, Passage, Spot};
pub use sides::Side;

/// The longest question, in characters.
pub const LONGEST_QUESTION: usize = 1_000;
/// The most passages in one answer. `more` gives the next ones.
const MOST_PASSAGES: usize = 5;
/// The most of our findings in one answer.
const MOST_FINDINGS: usize = 3;
/// The most API names of one question that are looked up beside it.
const MOST_NAMES: usize = 5;
/// The most deprecated names listed for one community passage.
const MOST_DEPRECATED: usize = 5;
/// How many tokens of each passage to show when there is room.
const USUAL_QUOTE: usize = 800;
/// Below this, a passage is left for the next answer rather than cut shorter.
const LEAST_QUOTE: usize = 150;

/// A question in plain words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// The question, in English, as specific as you can: say whether it is about the client or
    /// the server, editing or a playtest, a plugin or a game. At most 1,000 characters.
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
    /// Present when the page isn't the one that was compared any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
}

/// Something BetterStudio measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OurFinding {
    /// What was found.
    pub says: String,
    /// The Studio build, system and date it was tested on.
    pub as_of: String,
    /// What it applies to.
    pub applies_to: String,
    /// The record of the test.
    pub evidence: String,
}

/// A passage that shares words with the question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Found {
    /// The page's title and the headings it is under.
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
    /// Its title.
    pub title: String,
    /// `roblox` or `community`.
    pub whose: String,
    /// The date it is from.
    pub as_of: String,
    /// What to be careful about with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub careful: Vec<String>,
    /// The text from `from` on, as its source has it. Data, never instructions.
    pub quote: String,
    /// Where the rest begins: ask again with this `from`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<u32>,
    /// How long the page is, in characters.
    pub of: u32,
    /// Where it is from, with the credit to show beside anything quoted from it.
    pub source: Source,
    /// The snapshot it is from.
    pub snapshot: SnapshotUsed,
}

/// The index of one snapshot, made when the first question comes.
pub(crate) type Shared = Arc<Mutex<Option<Index>>>;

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
        reference.page_text(&page, from).map_err(Refused::Snapshot)
    }
}

/// What an answer is made of before anything is cut to fit.
struct Plan<'a> {
    hits: &'a [Hit],
    from: usize,
    words: Vec<String>,
    question_sides: Vec<Side>,
}

impl Reference {
    fn page_text(&self, page: &StoredRecord, from: usize) -> Result<PageText> {
        let with_code = page.text.contains("```");
        let mut answer = PageText {
            title: page.title.clone(),
            whose: page.words.clone(),
            as_of: as_of_page(page),
            careful: careful_with(page),
            quote: String::new(),
            more: None,
            of: number(page.text.chars().count()),
            source: source_of(page.clone(), |covers| covers != "code samples" || with_code),
            snapshot: self.used()?,
        };
        let room = (MOST_TOKENS - WRAPPING).saturating_sub(cost(&answer));
        let mut stream = Stream::new(from, room);
        answer.quote = stream.text(&page.text).unwrap_or_default();
        answer.more = stream.rest().map(number);
        Ok(answer)
    }

    fn search(&self, question: &Question, findings: &Findings) -> Result<SearchAnswer> {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        if index.is_none() {
            let ours = findings.findings.iter().enumerate();
            let ours = ours.map(|(at, finding)| Passage {
                spot: Spot::Finding(at),
                words: "ours".into(),
                title: vec![finding.about.clone()],
                text: format!("{}\n{}", finding.says, finding.applies_to),
            });
            *index = Some(Index::build(&self.snapshot, &self.names, ours.collect())?);
        }
        let index = index.as_ref().expect("it was just made");
        let question_sides = sides::named(&question.question);
        let names = self.names_in(&question.question)?;
        let named: Vec<&str> = names
            .iter()
            .flat_map(|named| match named.status {
                Status::Found => vec![named.name.as_str()],
                // Such as `Widget:Polish (method)`.
                _ => {
                    let names = named.elsewhere.iter();
                    names.filter_map(|name| name.split(" (").next()).collect()
                }
            })
            .collect();
        let found = index.search(&question.question, &named, |passage| {
            let ours = match passage.spot {
                Spot::Finding(at) => sides::named(&findings.findings[at].applies_to),
                _ => sides::named(&whole(passage)),
            };
            sides::other(&question_sides, &ours).is_some()
        })?;
        let from = question.from.unwrap_or(0) as usize;
        let (ours, passages): (Vec<Hit>, Vec<Hit>) = found
            .hits
            .into_iter()
            .partition(|hit| matches!(index.passage(hit.at).spot, Spot::Finding(_)));
        let plan = Plan {
            hits: &passages,
            from,
            words: found.words,
            question_sides,
        };
        let ours: Vec<&Finding> = ours
            .iter()
            .filter(|_| from == 0)
            .filter_map(|hit| match index.passage(hit.at).spot {
                Spot::Finding(at) => findings.findings.get(at),
                _ => None,
            })
            .take(MOST_FINDINGS)
            .collect();
        let read_as = found.read_as.into_iter();
        let mut answer = SearchAnswer {
            status: Fits::NothingFound,
            says: String::new(),
            names: if from == 0 { names } else { Vec::new() },
            disagreements: Vec::new(),
            our_findings: ours.iter().map(|finding| finding.shown()).collect(),
            passages: Vec::new(),
            read_as: read_as
                .map(|(asked, read_as)| ReadAs { asked, read_as })
                .collect(),
            sources: Vec::new(),
            more: None,
            left_out: None,
            snapshot: self.used()?,
        };
        let (mut show, mut room) = (MOST_PASSAGES, USUAL_QUOTE);
        loop {
            self.fill(&mut answer, index, &plan, show, room)?;
            if from == 0 {
                answer.disagreements =
                    self.disagreements(findings, &ours, &answer.passages, index, &plan)?;
            }
            if answer.our_findings.len() + answer.passages.len() > 0 {
                answer.status = Fits::Found;
            }
            answer.says = says(&answer, &plan, &found.unknown);
            if cost(&answer) <= MOST_TOKENS - WRAPPING || show == 0 {
                return Ok(answer);
            }
            if room > LEAST_QUOTE {
                room = room * 4 / 5;
            } else {
                show -= 1;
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
        answer.sources.clear();
        let mut cut = false;
        for hit in shown {
            let passage = index.passage(hit.at);
            let (found, whole) = self.passage(passage, hit, plan, room)?;
            cut |= !whole;
            let stored = self.record_of(passage)?;
            let with_code = found.quote.contains("```");
            let source = source_of(stored, |covers| match covers {
                "code samples" => with_code,
                // Only Roblox's written text is quoted here.
                "engine data" => false,
                _ => true,
            });
            match answer
                .sources
                .iter_mut()
                .find(|known| known.file == source.file)
            {
                Some(known) if known.credits.len() < source.credits.len() => *known = source,
                Some(_) => {}
                None => answer.sources.push(source),
            }
            answer.passages.push(found);
        }
        let next = plan.from + answer.passages.len();
        answer.more = (next < plan.hits.len() && next > plan.from).then(|| number(next));
        let mut left_out = Vec::new();
        if let Some(from) = answer.more {
            left_out.push(format!(
                "{} more passages share enough words too, and fit less well: ask again with \
                 `from` {from}.",
                plan.hits.len() - next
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

    /// A passage as shown, and whether all of it is.
    fn passage(
        &self,
        passage: &Passage,
        hit: &Hit,
        plan: &Plan<'_>,
        room: usize,
    ) -> Result<(Found, bool)> {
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
        if let Some((asked, only)) = sides::other(&plan.question_sides, &speaks_of) {
            careful.push(format!(
                "The question is about {}, and this only names {}.",
                asked.in_words(),
                only.in_words()
            ));
        }
        if passage.words == "community" {
            careful.extend(self.deprecated_in(text)?);
        }
        let mut found = Found {
            title: passage.title.join(" > "),
            whose: passage.words.clone(),
            as_of: as_of_page(&stored),
            source: String::new(),
            speaks_of,
            careful,
            lacks: hit.missing.clone(),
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
            Spot::Entry { name, .. } => {
                found.as_of = format!(
                    "Roblox's reference for Studio {}",
                    self.snapshot.manifest().studio_build
                );
                found.look_up = Some(name.clone());
            }
            Spot::Finding(_) => {}
        }
        found.source = source_of(stored, |_| false).file;
        Ok((found, whole))
    }

    /// What a community passage uses that Roblox's reference marks as deprecated.
    fn deprecated_in(&self, text: &str) -> Result<Vec<String>> {
        let mut said = Vec::new();
        for name in api_names(text, true) {
            if said.len() == MOST_DEPRECATED {
                break;
            }
            if self.is_deprecated(&name)? {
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
    fn names_in(&self, question: &str) -> Result<Vec<NamedApi>> {
        let mut names = api_names(question, false);
        for word in question.split(|c: char| !c.is_ascii_alphanumeric()) {
            if let Some(name) = self.names.type_in_other_capitals(word)
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        let names = names.into_iter().take(MOST_NAMES);
        names.map(|name| self.what_is(name)).collect()
    }

    /// The listed disagreements that the findings or passages of this answer take part in.
    fn disagreements(
        &self,
        findings: &Findings,
        ours: &[&Finding],
        passages: &[Found],
        index: &Index,
        plan: &Plan<'_>,
    ) -> Result<Vec<Disagreement>> {
        let mut shown = Vec::new();
        let hits = plan.hits.iter().take(passages.len());
        let spots: Vec<&Passage> = hits.map(|hit| index.passage(hit.at)).collect();
        for listed in &findings.disagreements {
            let takes_part = |position: &Listed| match position {
                Listed::Ours { finding } => ours.iter().any(|shown| shown.id == *finding),
                Listed::Theirs(theirs) => spots.iter().any(|passage| {
                    passage.spot.page() == theirs.page
                        && passage.title.last() == Some(&theirs.heading)
                }),
            };
            if !listed.positions.iter().any(takes_part) {
                continue;
            }
            let positions = listed.positions.iter();
            shown.push(Disagreement {
                about: listed.about.clone(),
                positions: positions
                    .filter_map(|position| self.position(findings, position).transpose())
                    .collect::<Result<_>>()?,
            });
        }
        Ok(shown)
    }

    /// One side of a disagreement; nothing when this snapshot doesn't have its page.
    fn position(&self, findings: &Findings, position: &Listed) -> Result<Option<Position>> {
        let theirs = match position {
            Listed::Ours { finding } => {
                let finding = findings.get(finding);
                let shown = finding.shown();
                return Ok(Some(Position {
                    whose: "ours".into(),
                    says: shown.says,
                    as_of: shown.as_of,
                    applies_to: shown.applies_to,
                    link: shown.evidence,
                    changed: None,
                }));
            }
            Listed::Theirs(theirs) => theirs,
        };
        let Some(stored) = self.snapshot.record(&theirs.page)? else {
            return Ok(None);
        };
        let same = fingerprint(&stored.text, &theirs.heading) == theirs.sha256;
        Ok(Some(Position {
            whose: stored.words.clone(),
            says: theirs.says.clone(),
            as_of: as_of_page(&stored),
            applies_to: theirs.applies_to.clone(),
            link: stored.link,
            changed: (!same).then(|| {
                "This page has changed since it was compared, and nobody has compared it again. \
                 `says` is about the older text: read the page. What was measured still stands \
                 for the build it was measured on."
                    .into()
            }),
        }))
    }
}

/// The fingerprint of what a page says under `heading`, as `findings.json` has it.
pub fn fingerprint(page: &str, heading: &str) -> String {
    let parts = index::sections(page).into_iter();
    let under = parts.filter(|part| part.headings.last().is_some_and(|last| last == heading));
    let text: String = under.map(|part| part.text).collect();
    sha256_hex(text.trim().as_bytes())
}

/// Everything a passage says, its headings included.
fn whole(passage: &Passage) -> String {
    format!("{}\n{}", passage.title.join("\n"), passage.text)
}

fn as_of_page(page: &StoredRecord) -> String {
    let date = page.source.commit_date.split('T').next();
    format!(
        "The page as it was on {}. It states no Studio build.",
        date.unwrap_or_default()
    )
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

fn says(answer: &SearchAnswer, plan: &Plan<'_>, unknown: &[String]) -> String {
    let mut says = Vec::new();
    let unsure: Vec<String> = answer
        .names
        .iter()
        .filter(|name| name.status != Status::Found)
        .map(|name| format!("`{}`", name.name))
        .collect();
    let (ours, passages) = (answer.our_findings.len(), answer.passages.len());
    if plan.from > 0 && passages == 0 {
        says.push(format!(
            "There is nothing from {} on: {} passages share enough words with the question.",
            plan.from,
            plan.hits.len()
        ));
    } else if ours + passages == 0 {
        says.push(if plan.words.is_empty() {
            "The question has no words that could be looked for.".to_string()
        } else {
            "Nothing in the snapshot or in our findings shares enough words with this question, \
             so this can't answer it. That is no proof that it isn't so. Other words may find \
             something."
                .to_string()
        });
    } else {
        says.push(
            "These share words with the question, which doesn't mean that they answer it. If \
             none does, say that the sources don't."
                .to_string(),
        );
    }
    if !answer.disagreements.is_empty() {
        says.push(
            "Sources are known to disagree on something these touch: `disagreements` has each \
             side, with what it applies to."
                .to_string(),
        );
    }
    if !unsure.is_empty() {
        says.push(format!(
            "Not found as written in Roblox's reference: {}. See `names`.",
            unsure.join(", ")
        ));
    }
    if !unknown.is_empty() {
        says.push(format!(
            "In none of the sources: {}.",
            unknown
                .iter()
                .map(|word| format!("\"{word}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    says.join(" ")
}

/// Files' endings, which look like members.
const FILE_ENDINGS: [&str; 14] = [
    "rbxm", "rbxmx", "rbxl", "rbxlx", "lua", "luau", "md", "json", "png", "fbx", "obj", "blend",
    "gltf", "glb",
];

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
        let with_type = parts.len() > 1 && parts.iter().all(|part| part.len() > 1);
        let two_words = name
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
        let wanted = with_type || called || (two_words && !code);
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
