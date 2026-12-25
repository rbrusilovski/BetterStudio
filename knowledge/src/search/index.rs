//! Which passages share the most words with a question.
//!
//! It compares words, not meaning, and runs on this computer alone. What goes by meaning is joined to
//! it in [`super::joined`]. The index is made from the
//! snapshot, in memory only, and holds nothing of the engine data (row 3b).

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::Connection;

use crate::error::Result;
use crate::import::description;
use crate::lookup::names::Names;
use crate::lookup::near;
use crate::store::{Snapshot, unreadable};

/// A section longer than this is cut at the next empty line, and at any line at half as much more.
const LONG_SECTION: usize = 2_000;
/// And at this length wherever it is, in code and inside a line too: each answer reads all of the
/// sections it shows. The longest today has 7,485 bytes.
const LONGEST_SECTION: usize = 20_000;
/// The most of a heading that is kept, in characters: every section below repeats it. The longest
/// today has 154.
const LONGEST_HEADING: usize = 300;
/// Headings after this many of one page are read as text. The most today is 75.
const MOST_HEADINGS: usize = 500;
/// And so are those after which the copies of its headings and its title would be longer than the
/// page itself and this many bytes. The most today is a third of a page.
const COPIED_HEADINGS: usize = 10_000;
/// How much of a question a passage must share, with each word counted by how rare it is.
const ENOUGH: f64 = 0.6;
/// For every so many words of a question, one that a passage lacks isn't held against it: a long
/// question has details that no page has.
const ONE_ODD_WORD_IN: usize = 5;
/// With fewer passages than this that share enough, chance is likely, unless one has this many of
/// the words in its title.
const FEW: usize = 5;
const TITLE_WORDS: usize = 2;
/// A finding of ours or a listed disagreement goes before every page, so the words that it shares
/// must be rarer together than one passage in this many. "Script" alone isn't. In a snapshot with fewer passages, one that no other
/// has is enough.
const TELLING: f64 = 200.0;
/// And this much of its title must be in the question. "How do I run a script on the server?" has two words of
/// a title about reading scripts through the MCP server, and is about something else.
const ABOUT_IT: f64 = 0.25;
/// How many passages of one page go before the others.
const PER_PAGE: usize = 2;
/// How many entries go first for a name that several types have.
const PER_NAME: usize = 2;
/// Neighbours in the question count up to this much more where they stand within so many words of
/// each other: "proximity prompt" is about something else than both words on one long page.
const TOGETHER: f64 = 1.0;
const WORDS_APART: usize = 10;
/// How much a page's best passages lift each of its passages.
const PAGE_PASSAGES: usize = 3;
/// Community pages and talks written down count less than Roblox's pages.
const COMMUNITY: f64 = 0.75;
const TALK: f64 = 0.6;
/// The entry of a name that is in the question counts more.
const NAMED: f64 = 2.0;
/// Something that is only about the other side, such as the server when the client was asked about.
const OTHER_SIDE: f64 = 0.5;
/// The most words of one question that are looked for.
const MOST_WORDS: usize = 40;
/// How well a passage matches: higher is better.
const BY_RANK: &str = "-bm25(f, 4.0, 1.0)";
/// For who only needs to know which passages match: that is much quicker.
const UNRANKED: &str = "0.0";
/// A misspelled word is only read as one that is in the sources at least this often.
const COMMON: u32 = 20;
/// A word that no more pages have than this can be misspelled itself. So can one that this many times
/// more pages have in another spelling.
const RARE: u32 = 3;
const RARE_BESIDE: u32 = 10;
/// Two words of a question are also looked for as one when Roblox writes them so this often.
const WRITTEN_AS_ONE: u32 = 3;
/// Two words with a capital are the name of something else, such as `Open Cloud`, when this many of
/// Roblox's pages write them so.
const WRITTEN_AS_A_NAME: usize = 2;
/// With a type in it, such as `Team Create`, more must, and more than write them small. The entry
/// of a class would be lost to pages that only once say `Red Player`.
const WITH_A_TYPE: usize = 5;
/// How many of the first passages are Roblox's, when that many share enough of the question.
const LEAST_OF_ROBLOX: usize = 2;

/// Words that say nothing about what a question is about.
const IGNORED: &str = "a about across actually after again all already also always am an and another any anyone \
    are around as at be been before being best between both but by came can come comes correct \
    correctly could did difference different do does doing done down during each easily either \
    else ever every everyone exist exists few find for from game games get gets getting give go \
    good got had happen happens has have having he here how i if in into is it its just keep know \
    let lets like look looking lot made make makes making many may me might mine more most much \
    must my need needs never new no nor not of off often old on once one ones only onto or other \
    our out over own per person people please possible put puts really right roblox same see shall \
    she should show showing shown shows simple so some someone something start still studio such \
    take takes tell tells than that the their them then there these they thing things this those \
    through to too under up us use used uses using very via want wants was way we were what when \
    where whether which while who whom whose why will with without work working works would you \
    your yours example ask later";

/// Words above that are often half of a name: `game pass` is also looked for as `gamepass`, and
/// `way point` as `waypoint`. The others never join a neighbour, or `a part` would be `apart`.
const HALF_A_NAME: [&str; 6] = ["game", "games", "start", "way", "work", "works"];
/// These only join the word before them: `set up` is `setup`, but `up right` isn't `upright`.
const SECOND_HALF: [&str; 7] = ["down", "in", "off", "out", "over", "through", "up"];

/// Forms of one word that don't share a stem. This is English, not Roblox: what a word has to do
/// with another is never guessed.
const IRREGULAR: &str = "bend bent, break broke broken, bring brought, build built, buy bought, \
    catch caught, child children, choose chose chosen, die died dying, draw drawn drew, \
    drive driven drove, fall fallen fell, feel felt, fly flew flown, foot feet, freeze froze frozen, \
    grow grew grown, hide hid hidden, hold held, keep kept, lose lost, mouse mice, ride rode ridden, \
    ring rang rung, run ran, sell sold, send sent, shake shook shaken, shoot shot, \
    shrink shrank shrunk, sing sang sung, sink sank sunk, sit sat, slide slid, speak spoke spoken, \
    spend spent, spin spun, stand stood, steal stole stolen, stick stuck, strike struck, \
    sweep swept, swim swam swum, swing swung, teach taught, tear tore torn, throw threw thrown, \
    wake woke woken, wear wore worn, win won, write wrote written, axis axes, analysis analyses, \
    vertex vertices, index indices, matrix matrices, vortex vortices, appendix appendices";
/// British spellings, and the American ones that Roblox uses.
const BRITISH: [(&str, &str); 11] = [
    ("armour", "armor"),
    ("behaviour", "behavior"),
    ("catalogue", "catalog"),
    ("centre", "center"),
    ("colour", "color"),
    ("favour", "favor"),
    ("grey", "gray"),
    ("licence", "license"),
    ("neighbour", "neighbor"),
    ("isation", "ization"),
    ("ise", "ize"),
];

/// Where a passage is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spot {
    /// In a page, from this character on.
    Page { record: String, from: usize },
    /// The written text about one name of the engine reference.
    Entry { record: String, name: String },
    /// One of our findings, by its place in the list.
    Finding(usize),
    /// A listed disagreement, by its place in the list.
    Disagreement(usize),
}

impl Spot {
    /// The record it is in.
    pub fn page(&self) -> &str {
        match self {
            Spot::Page { record, .. } => record,
            Spot::Entry { record, .. } => record,
            Spot::Finding(_) | Spot::Disagreement(_) => "",
        }
    }

    /// Whether BetterStudio wrote it.
    pub fn is_ours(&self) -> bool {
        matches!(self, Spot::Finding(_) | Spot::Disagreement(_))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Passage {
    pub spot: Spot,
    /// `roblox`, `community` or `ours`.
    pub words: String,
    /// The page's title and the headings the passage is under.
    pub title: Vec<String>,
    pub text: String,
}

impl Passage {
    /// Whether it is about one of these names: its title has it, as it is written.
    fn is_about(&self, names: &[String]) -> bool {
        self.title.iter().any(|title| has_any(title, names))
    }

    /// What the model for the search by meaning reads of it.
    pub fn for_the_model(&self) -> String {
        format!("{}\n{}", self.title.join(" > "), self.text)
    }

    /// Whether it has one of these names anywhere, as it is written.
    fn names_any(&self, names: &[String]) -> bool {
        self.is_about(names) || has_any(&self.text, names)
    }
}

fn has_any(text: &str, names: &[String]) -> bool {
    let mut words = text.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    words.any(|word| names.iter().any(|name| name == word))
}

/// A passage that shares enough words with a question.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hit {
    /// Its place in [`Index::passage`].
    pub at: usize,
    /// The question's words that aren't in it.
    pub missing: Vec<String>,
    /// How much of the question it has: 1 for all of it.
    pub share: f64,
    /// BetterStudio wrote it, and it shares enough words but seems to be about something else.
    pub aside: bool,
}

/// What a question gave.
#[derive(Debug, Default)]
pub(crate) struct Hits {
    /// Best first.
    pub hits: Vec<Hit>,
    /// Only a few passages share enough, and what they are about isn't in the question: most
    /// likely chance.
    pub weak: bool,
    /// The words that were looked for.
    pub words: Vec<String>,
    /// Words that are in none of the sources.
    pub unknown: Vec<String>,
    /// Misspelled words, and what each was read as.
    pub read_as: Vec<(String, String)>,
    /// These only fit when a word that the sources have was misspelled in the question.
    pub is_guess: bool,
    /// The question has more words than are looked for.
    pub cut: bool,
    /// Which passages have each of `words`.
    rows: Vec<Shares>,
}

impl Hits {
    /// Passage `at`, which something else than its words found.
    pub fn beside(&self, at: usize) -> Hit {
        let there = self.rows.iter().map(|row| row.by_passage.contains_key(&at));
        let has: Vec<bool> = there.collect();
        Hit {
            at,
            missing: self.missing(&has),
            share: share_of(&self.rows, &has),
            aside: false,
        }
    }

    /// The words that something doesn't have.
    fn missing(&self, has: &[bool]) -> Vec<String> {
        let has = has.iter().zip(&self.words);
        let missing = has.filter(|(has, _)| !**has);
        missing.map(|(_, word)| word.clone()).collect()
    }
}

#[derive(Debug)]
pub(crate) struct Index {
    db: Connection,
    passages: Vec<Passage>,
    /// The passages of each entry of the reference.
    entries: HashMap<String, Vec<usize>>,
    /// How much the title of each of BetterStudio's own passages says. They stand first in
    /// `passages`.
    titles: Vec<f64>,
    /// Every word in the sources.
    vocabulary: Vocabulary,
}

type Vocabulary = HashMap<String, Known>;

/// How much a word is used.
#[derive(Debug, Clone, Copy, Default)]
struct Known {
    times: u32,
    /// How often in Roblox's words alone, so that no other page decides what is written as one.
    by_roblox: u32,
    /// On how many pages. All that one other source than Roblox has count as one, so that it can't
    /// make a word common.
    pages: u32,
    /// The last passage it was in, while the pages are counted.
    last: usize,
}

/// The names in a question.
#[derive(Debug, Default)]
pub(crate) struct Named {
    /// For each API name, the entries of the reference that have it.
    pub entries: Vec<Vec<String>>,
    /// Names of one function or tool, such as `run_all` and `PolishAll`. Whatever BetterStudio
    /// wrote about one of them is about the question.
    pub functions: Vec<String>,
    /// The words of every API name without its type, in small letters. What BetterStudio wrote is
    /// only about the question when it has one of them.
    pub members: Vec<String>,
    /// The types in `Type.Member`, in small letters. What BetterStudio wrote about the member
    /// needn't have the type.
    pub types: Vec<String>,
}

fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    pieces(text).map(str::to_lowercase)
}

/// `question` without the ends of `it's`, `you're` and such, and without `doesn't` and its like,
/// whose halves aren't words.
fn without_short_forms(question: &str) -> String {
    let words = question.split_whitespace().map(|word| {
        let Some((start, end)) = word.rsplit_once(['\'', '’']) else {
            return word;
        };
        let end = end.trim_end_matches(|c: char| !c.is_alphanumeric());
        match end.to_lowercase().as_str() {
            "t" => "",
            "s" | "re" | "ve" | "ll" | "d" | "m" => start,
            _ => word,
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Whether a word is one that says nothing about what a question is about.
pub(crate) fn is_ignored(word: &str) -> bool {
    let word = word.to_lowercase();
    word.chars().count() < 2 || IGNORED.split_whitespace().any(|ignored| ignored == word)
}

/// Whether a word on `pages` is rare beside one on `others`.
fn is_rare_beside(pages: u32, others: u32) -> bool {
    pages.saturating_mul(RARE_BESIDE) <= others
}

/// Whether `question` has nothing but such words.
pub(crate) fn says_nothing(question: &str) -> bool {
    pieces(&without_short_forms(question)).all(is_ignored)
}

/// Two neighbours in a question as one word, when they can be one. With a hyphen between them they
/// always can: `add-on` is `addon`, while `drag on` isn't `dragon`.
fn joined(first: &str, second: &str, hyphen: bool) -> Option<String> {
    let first_can = !is_ignored(first) || HALF_A_NAME.contains(&first.to_lowercase().as_str());
    let small = second.to_lowercase();
    let half = HALF_A_NAME.iter().chain(&SECOND_HALF);
    let second_can = !is_ignored(second) || half.into_iter().any(|half| *half == small);
    (hyphen || (first_can && second_can)).then(|| format!("{first}{second}").to_lowercase())
}

/// `TweenService` as `Tween Service`, so that a question in plain words finds it.
fn apart(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (at, letter) in letters.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| letters[at]);
        let next = letters.get(at + 1);
        let starts = letter.is_uppercase()
            && before.is_some_and(|before| {
                before.is_lowercase()
                    || before.is_ascii_digit()
                    || (before.is_uppercase() && next.is_some_and(|next| next.is_lowercase()))
            });
        if starts {
            out.push(' ');
        }
        out.push(*letter);
    }
    out
}

/// `text` without addresses and HTML tags, whose words aren't what a passage says.
fn said(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(char::is_whitespace) {
        let address = piece
            .find("](")
            .or(piece.find("http://"))
            .or(piece.find("https://"));
        out.push_str(address.map_or(piece, |at| &piece[..at]));
        out.push(' ');
    }
    let mut kept = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(start) = rest.find('<') {
        kept.push_str(&rest[..start]);
        kept.push(' ');
        let tag = &rest[start + 1..];
        let is_tag = tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        rest = tag;
        if is_tag {
            // With no `>` left, nothing after this is a tag either.
            let Some(end) = tag.find('>') else { break };
            rest = &tag[end + 1..];
        }
    }
    kept.push_str(rest);
    kept
}

/// A heading's level and text.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    let text = line[level..].strip_prefix([' ', '\t'])?;
    (1..=6).contains(&level).then_some((level, text.trim()))
}

/// One part of a page.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    /// The headings it is under, outermost first.
    pub headings: Vec<String>,
    /// Where it begins, counted in characters.
    pub from: usize,
    pub text: String,
}

/// A page in parts that can be read alone: by heading, and in several where that is long. `title`
/// is what each part has above its headings.
pub(crate) fn sections(title: &str, text: &str) -> Vec<Section> {
    let most_copied = text.len() + COPIED_HEADINGS;
    let mut copied = 0;
    let mut sections: Vec<Section> = Vec::new();
    let mut under: Vec<(usize, String)> = Vec::new();
    let mut part = String::new();
    let (mut from, mut at, mut in_code, mut headings) = (0, 0, false, 0);
    let mut end = |part: &mut String, under: &[(usize, String)], from: usize| {
        if !part.trim().is_empty() {
            sections.push(Section {
                headings: under.iter().map(|(_, text)| text.clone()).collect(),
                from,
                text: std::mem::take(part),
            });
        }
        part.clear();
    };
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            in_code = !in_code;
        }
        let found = if in_code || headings == MOST_HEADINGS || copied > most_copied {
            None
        } else {
            heading(line)
        };
        headings += usize::from(found.is_some());
        if let Some((level, heading)) = found {
            end(&mut part, &under, from);
            from = at;
            under.retain(|(above, _)| *above < level);
            under.push((level, heading.chars().take(LONGEST_HEADING).collect()));
            let above = under.iter().map(|(_, text)| text.len());
            copied += title.len() + above.sum::<usize>();
        } else {
            let mut rest = line;
            let mut began = at;
            while part.len() + rest.len() > LONGEST_SECTION {
                let cut = rest.floor_char_boundary(LONGEST_SECTION - part.len());
                let (start, after) = rest.split_at(cut);
                part.push_str(start);
                began += start.chars().count();
                end(&mut part, &under, from);
                (from, rest) = (began, after);
            }
            part.push_str(rest);
            let most = if line.trim().is_empty() {
                LONG_SECTION
            } else {
                LONG_SECTION * 3 / 2
            };
            if !in_code && part.len() > most {
                end(&mut part, &under, from);
                from = at + line.chars().count();
            }
        }
        at += line.chars().count();
    }
    end(&mut part, &under, from);
    sections
}

impl Index {
    /// Makes the index of `passages`, as [`passages`] gives them, and does `beside` with them in the
    /// same time.
    pub fn of<T: Send>(
        passages: Vec<Passage>,
        beside: impl FnOnce(&[Passage]) -> T + Send,
    ) -> Result<(Self, T)> {
        let ours = passages.iter().take_while(|passage| passage.spot.is_ours());
        let ours = ours.count();
        let db = Connection::open_in_memory().map_err(unreadable)?;
        let (vocabulary, beside) = std::thread::scope(|scope| {
            let beside = scope.spawn(|| beside(&passages));
            let vocabulary = fill(&db, &passages).map_err(unreadable);
            (vocabulary, beside.join().expect("it doesn't panic"))
        });
        let vocabulary = vocabulary?;
        let mut entries: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, passage) in passages.iter().enumerate() {
            if let Spot::Entry { name, .. } = &passage.spot {
                entries.entry(name.clone()).or_default().push(at);
            }
        }
        let mut index = Self {
            db,
            passages,
            entries,
            titles: Vec::new(),
            vocabulary,
        };
        for passage in &index.passages[..ours] {
            let rows = index.rows(&passage.title.join(" "), &mut Hits::default(), false)?;
            index.titles.push(rows.iter().map(|row| row.weight).sum());
        }
        Ok((index, beside))
    }

    pub fn passage(&self, at: usize) -> &Passage {
        &self.passages[at]
    }

    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }

    /// The passages that share enough words with `question`, best first. `named` are the names in
    /// it: the best entry of each goes first. `other_side` says which passages are about something
    /// else than it asks. The best community passage has a place among the first `page`.
    pub fn search(
        &self,
        question: &str,
        named: &Named,
        other_side: impl Fn(&Passage) -> bool,
        page: usize,
    ) -> Result<Hits> {
        let found = self.search_once(question, named, &other_side, page, false)?;
        if !found.hits.is_empty() {
            return Ok(found);
        }
        // A few pages with the same misspelled word mustn't hide what was meant. A rare word is most
        // often spelled right, though, so this is never more than a guess.
        let mut doubted = self.search_once(question, named, &other_side, page, true)?;
        doubted.is_guess = !doubted.read_as.is_empty() && !doubted.hits.is_empty();
        Ok(if doubted.is_guess { doubted } else { found })
    }

    /// With `doubt`, a rare word that looks like a slip is also looked for as the common one that was
    /// meant. Then a passage must have every word.
    fn search_once(
        &self,
        question: &str,
        named: &Named,
        other_side: &impl Fn(&Passage) -> bool,
        page: usize,
        doubt: bool,
    ) -> Result<Hits> {
        let mut found = Hits::default();
        let mut rows = self.rows(question, &mut found, doubt)?;
        for (row, word) in rows.iter_mut().zip(&found.words) {
            row.is_type = named.types.contains(word);
            row.is_member = named.members.contains(word);
        }
        let mut scores: BTreeMap<usize, Score> = BTreeMap::new();
        // For each page, which of the words it has anywhere, and how well each passage matches.
        let mut pages: HashMap<&str, (Vec<bool>, Vec<f64>)> = HashMap::new();
        for (number, row) in rows.iter().enumerate() {
            for (at, share) in &row.by_passage {
                let score = scores
                    .entry(*at)
                    .or_insert_with(|| Score::none_of(rows.len()));
                score.rank += share.rank;
                score.titles += usize::from(share.in_title);
                score.has[number] = true;
                let (has, _) = pages
                    .entry(self.passages[*at].spot.page())
                    .or_insert_with(|| (vec![false; rows.len()], Vec::new()));
                has[number] = true;
            }
        }
        // An entry is there for its name, also when that is a word that isn't looked for.
        let mut entries: Vec<Vec<usize>> = Vec::new();
        for names in &named.entries {
            let of_name = names.iter().filter_map(|name| self.entries.get(name));
            entries.push(of_name.flatten().copied().collect());
            for at in entries.last().into_iter().flatten() {
                let none = || Score::none_of(rows.len());
                scores.entry(*at).or_insert_with(none);
            }
        }
        for (at, share) in self.together(&rows)? {
            if let Some(score) = scores.get_mut(&at) {
                score.rank *= 1.0 + TOGETHER * share;
            }
        }
        for (at, score) in &scores {
            if let Some((_, ranks)) = pages.get_mut(self.passages[*at].spot.page()) {
                ranks.push(score.rank);
            }
        }
        let lift: HashMap<&str, f64> = pages
            .into_iter()
            .map(|(page, (has, mut ranks))| {
                ranks.sort_by(|a, b| b.total_cmp(a));
                let best: f64 = ranks.iter().take(PAGE_PASSAGES).sum();
                (page, best / PAGE_PASSAGES as f64 * share_of(&rows, &has))
            })
            .collect();
        let rank = |at: usize| {
            let passage = &self.passages[at];
            let score = &scores[&at];
            let mut rank = score.rank * self.share(at, &rows, score, 0).powf(1.5);
            // Ours aren't one page, so they don't lift each other.
            if !passage.spot.is_ours() {
                rank += lift.get(passage.spot.page()).copied().unwrap_or(0.0);
            }
            if passage.words == "community" {
                rank *= COMMUNITY;
            }
            if passage.spot.page().contains("/videos/") {
                rank *= TALK;
            }
            if other_side(passage) {
                rank *= OTHER_SIDE;
            }
            rank
        };
        let best_first =
            |a: &(f64, usize), b: &(f64, usize)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
        for of_name in &mut entries {
            let mut ranked: Vec<(f64, usize)> = of_name.iter().map(|at| (rank(*at), *at)).collect();
            ranked.sort_by(best_first);
            *of_name = ranked
                .into_iter()
                .take(PER_NAME)
                .map(|(_, at)| at)
                .collect();
        }
        let first_of_name: HashSet<usize> = entries.iter().flatten().copied().collect();
        let odd = rows.len() / ONE_ODD_WORD_IN;
        let telling_from = TELLING.min(self.passages.len() as f64 / 2.0).ln();
        let telling = |score: &Score| {
            let shared = rows.iter().zip(&score.has).filter(|(_, has)| **has);
            shared.map(|(row, _)| row.weight).sum::<f64>() >= telling_from
        };
        let about_it = |at: usize| {
            let in_title = |row: &&Shares| row.by_passage.get(&at).is_some_and(|of| of.in_title);
            let shared: f64 = rows.iter().filter(in_title).map(|row| row.weight).sum();
            shared >= self.titles[at] * ABOUT_IT
        };
        let has_a_name = |score: &Score| {
            let mut names = rows.iter().zip(&score.has).filter(|(row, _)| row.is_member);
            named.members.is_empty() || names.any(|(_, has)| *has)
        };
        let is_about = |at: usize, score: &Score| {
            let passage = &self.passages[at];
            (about_it(at) && has_a_name(score)) || passage.names_any(&named.functions)
        };
        let wanted = |at: usize, score: &Score| {
            let passage = &self.passages[at];
            let enough = if doubt {
                score.has.iter().all(|has| *has)
            } else {
                self.share(at, &rows, score, odd) >= ENOUGH
            };
            if passage.spot.is_ours() {
                (enough && telling(score)) || passage.is_about(&named.functions)
            } else {
                enough || first_of_name.contains(&at)
            }
        };
        let wanted = scores.iter().filter(|(at, score)| wanted(**at, score));
        let mut ranked: Vec<(f64, usize)> = wanted
            .map(|(at, _)| {
                let named = first_of_name.contains(at);
                (rank(*at) * if named { NAMED } else { 1.0 }, *at)
            })
            .collect();
        ranked.sort_by(best_first);
        let (ours, ranked): (Vec<_>, Vec<_>) = ranked
            .into_iter()
            .partition(|(_, at)| self.passages[*at].spot.is_ours());
        let titles = TITLE_WORDS.min(rows.len());
        let is_named = |at: &usize| scores[at].titles >= titles || first_of_name.contains(at);
        let few = !ranked.is_empty() && ranked.len() < FEW;
        // One word that is left of a question is as little to go by as a few passages are.
        let doubtful = few || rows.len() == 1;
        found.weak = doubtful && !ranked.iter().any(|(_, at)| is_named(at));
        let (mut first, mut rest) = (Vec::new(), Vec::new());
        let mut of_page: HashMap<&str, usize> = HashMap::new();
        for (rank, at) in ranked {
            let of_page = of_page.entry(self.passages[at].spot.page()).or_default();
            *of_page += 1;
            let crowds = *of_page > PER_PAGE && !first_of_name.contains(&at);
            let list = if crowds || (few && !found.weak && !is_named(&at)) {
                &mut rest
            } else {
                &mut first
            };
            list.push((rank, at));
        }
        first.append(&mut rest);
        let best_of_names: Vec<usize> = entries
            .iter()
            .filter_map(|of| of.first().copied())
            .collect();
        let first = self.keep_places(first, &best_of_names, page, |at| {
            other_side(&self.passages[at])
        });
        for (_, at) in ours.into_iter().chain(first) {
            let hit = Hit {
                at,
                share: self.share(at, &rows, &scores[&at], 0),
                aside: self.passages[at].spot.is_ours() && !is_about(at, &scores[&at]),
                missing: found.missing(&scores[&at].has),
            };
            found.hits.push(hit);
        }
        found.rows = rows;
        Ok(found)
    }

    /// How much of a question passage `at` has. What BetterStudio wrote about a member needn't have
    /// its type, so there the type doesn't count.
    fn share(&self, at: usize, rows: &[Shares], score: &Score, odd: usize) -> f64 {
        let ours = self.passages[at].spot.is_ours();
        let rows = rows.iter().zip(&score.has);
        share_of_these(rows.filter(|(row, _)| !(ours && row.is_type)), odd)
    }

    /// `ranked` with the best entry of each name in the question first, so that no lack of room
    /// takes it out, and then Roblox's best. Roblox's pages can fill the other places of the first
    /// `page`, and what the community says may differ: its best passage gets one of them, unless it
    /// fits less than half as well as what it takes the place of.
    fn keep_places(
        &self,
        ranked: Vec<(f64, usize)>,
        best_of_names: &[usize],
        page: usize,
        other_side: impl Fn(usize) -> bool,
    ) -> Vec<(f64, usize)> {
        let mut kept: HashSet<usize> = HashSet::new();
        for at in best_of_names {
            if kept.len() < page {
                kept.insert(*at);
            }
        }
        // Roblox's best, or a few pages full of common words could take all the places.
        let robloxs = ranked
            .iter()
            .filter(|(_, at)| self.passages[*at].words == "roblox");
        let robloxs = robloxs.take(LEAST_OF_ROBLOX);
        let robloxs: Vec<usize> = robloxs.map(|(_, at)| *at).collect();
        for at in &robloxs {
            if kept.len() < page {
                kept.insert(*at);
            }
        }
        let last = ranked
            .get(page.saturating_sub(1))
            .map_or(0.0, |last| last.0);
        let mut theirs = ranked
            .iter()
            .filter(|(_, at)| self.passages[*at].words == "community");
        if let Some((rank, at)) = theirs.next()
            && kept.len() < page
            && rank * 2.0 >= last
        {
            kept.insert(*at);
        }
        for (_, at) in &ranked {
            if kept.len() < page {
                kept.insert(*at);
            }
        }
        let (mut first, rest): (Vec<_>, Vec<_>) =
            ranked.into_iter().partition(|(_, at)| kept.contains(at));
        // An answer that is too long is cut from the end. What is only about the other side never
        // goes first.
        first.sort_by_key(|(_, at)| {
            if best_of_names.contains(at) && !other_side(*at) {
                0
            } else if robloxs.contains(at) {
                1
            } else {
                2
            }
        });
        first.extend(rest);
        first
    }

    /// Which passages have each word of `question`. What the words were goes in `found`.
    fn rows(&self, question: &str, found: &mut Hits, doubt: bool) -> Result<Vec<Shares>> {
        let mut rows = Vec::new();
        let question = without_short_forms(question);
        let all: Vec<&str> = pieces(&question).collect();
        // The words that a hyphen joins to the one before.
        let mut hyphens = HashSet::new();
        let mut before = 0;
        for word in question.split(['-', '\u{2010}', '\u{2011}']) {
            if before > 0 && word.starts_with(char::is_alphanumeric) {
                hyphens.insert(before);
            }
            before += pieces(word).count();
        }
        for (at, piece) in all.iter().enumerate() {
            let asked = piece.to_lowercase();
            if is_ignored(&asked) || found.words.contains(&asked) {
                continue;
            }
            if found.words.len() == MOST_WORDS {
                found.cut = true;
                break;
            }
            let mut as_one = Vec::new();
            // With the word before it, and with the one after it.
            for second in [at, at + 1] {
                let (Some(first), Some(last)) = (
                    second.checked_sub(1).map(|first| all[first]),
                    all.get(second),
                ) else {
                    continue;
                };
                let Some(both) = joined(first, last, hyphens.contains(&second)) else {
                    continue;
                };
                let written = self.vocabulary.get(&both).map_or(0, |of| of.by_roblox);
                if written >= WRITTEN_AS_ONE {
                    as_one.push(both);
                }
            }
            let mut shares = self.shares(&self.forms(piece))?;
            for both in as_one {
                shares = self.either(shares, self.shares(&[both])?);
            }
            let is_unknown = shares.by_passage.is_empty();
            if is_unknown || doubt {
                let meant = self.correction(&asked);
                match meant.filter(|word| is_unknown || self.may_be_a_slip(&asked, word)) {
                    Some(word) if doubt && is_ignored(word) => {
                        found.read_as.push((asked, word.to_string()));
                        continue;
                    }
                    Some(word) => {
                        let corrected = self.shares(&[word.to_string()])?;
                        found.read_as.push((asked.clone(), word.to_string()));
                        shares = if is_unknown {
                            corrected
                        } else {
                            self.either(shares, corrected)
                        };
                    }
                    None if is_unknown => found.unknown.push(asked.clone()),
                    None => {}
                }
            }
            found.words.push(asked);
            rows.push(shares);
        }
        Ok(rows)
    }

    /// Whether `asked` can be a misspelled `word` although some pages have it: it looks like one, and
    /// only a few pages have it, also beside those that have the other.
    fn may_be_a_slip(&self, asked: &str, word: &str) -> bool {
        let pages = |word: &str| self.vocabulary.get(word).map_or(0, |known| known.pages);
        let is_rare = pages(asked) <= RARE || is_rare_beside(pages(asked), pages(word));
        is_rare && near::is_slip(asked, word)
    }

    /// The common word that is most likely meant by a misspelled one: the closest, but not one that
    /// itself looks like a slip of a far more common one.
    fn correction(&self, asked: &str) -> Option<&str> {
        let common = self.vocabulary.iter();
        let common = common.filter(|(word, known)| known.times >= COMMON && *word != asked);
        let common = common.map(|(word, known)| (word.as_str(), known.pages));
        let close = near::closest(asked, common);
        let is_right = |(word, pages): &&(&str, u32)| {
            let mut others = close.iter();
            *pages > RARE
                || !others
                    .any(|(other, of)| is_rare_beside(*pages, *of) && near::is_slip(word, other))
        };
        close.iter().find(is_right).map(|(word, _)| *word)
    }

    /// How else the sources may write a word: `DataStore` as `data store`, `built` as `build`,
    /// `vertex` as `vertices`, `colour` as `color`.
    fn forms(&self, asked: &str) -> Vec<String> {
        let small = asked.to_lowercase();
        let mut forms = Vec::new();
        let parts = apart(asked).to_lowercase();
        if parts != small {
            forms.push(parts);
        }
        let verbs = IRREGULAR.split(',').map(|forms| forms.split_whitespace());
        for mut group in verbs {
            if group.clone().any(|form| form == small) {
                forms.extend(group.by_ref().map(String::from));
            }
        }
        for (british, american) in BRITISH {
            if small.contains(british) {
                forms.push(small.replace(british, american));
            }
        }
        forms.push(small);
        forms
    }

    /// Which passages have a word in any of these forms.
    fn shares(&self, forms: &[String]) -> Result<Shares> {
        let any: Vec<String> = forms.iter().map(|form| format!("\"{form}\"")).collect();
        let any = any.join(" OR ");
        let mut by_passage: HashMap<usize, Share> = HashMap::new();
        for (at, rank) in self.matches(&any, BY_RANK)? {
            let in_title = false;
            by_passage.insert(at, Share { rank, in_title });
        }
        for (at, _) in self.matches(&format!("title : ({any})"), UNRANKED)? {
            if let Some(share) = by_passage.get_mut(&at) {
                share.in_title = true;
            }
        }
        Ok(Shares {
            forms: forms.to_vec(),
            weight: self.rarity(by_passage.len()),
            is_type: false,
            is_member: false,
            by_passage,
        })
    }

    /// How much a word counts that this many passages have.
    fn rarity(&self, passages: usize) -> f64 {
        ((self.passages.len() + 1) as f64 / (passages as f64 + 0.5)).ln()
    }

    /// The passages with a word, or with it and its neighbour written as one: `plug` or `plugin`.
    /// A word that was asked always counts, and neither counts more only for being the rarer one:
    /// `RichText` is rare, and the guide to it says `rich text`.
    fn either(&self, asked: Shares, as_one: Shares) -> Shares {
        let mut both = Shares {
            forms: asked.forms,
            by_passage: HashMap::new(),
            ..as_one
        };
        both.forms.extend(as_one.forms);
        let weights = [asked.weight, as_one.weight];
        for (of, weight) in [asked.by_passage, as_one.by_passage].iter().zip(weights) {
            for (at, share) in of {
                let none = Share {
                    rank: 0.0,
                    in_title: false,
                };
                let sum = both.by_passage.entry(*at).or_insert(none);
                sum.rank += share.rank / weight.max(1.0);
                sum.in_title |= share.in_title;
            }
        }
        both.weight = self.rarity(both.by_passage.len());
        for share in both.by_passage.values_mut() {
            share.rank *= both.weight.max(1.0);
        }
        both
    }

    /// Which of these pairs of words Roblox's pages write as a name inside a sentence, such as
    /// `with Open Cloud`. What the community writes doesn't count: it could take an API's name
    /// away. Nor is a name of something that begins with a word such as `the` or `new`.
    pub fn are_names(&self, pairs: &[Pair<'_>]) -> Result<Vec<bool>> {
        // Each passage is read once for all pairs: a question can have very many.
        let mut to_read: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (number, pair) in pairs.iter().enumerate() {
            let first = pair.first;
            if is_ignored(first) && !HALF_A_NAME.contains(&&*first.to_lowercase()) {
                continue;
            }
            for at in self.with_phrase(&format!("\"{first} {}\"", pair.second))? {
                if self.passages[at].words == "roblox" {
                    to_read.entry(at).or_default().push(number);
                }
            }
        }
        let small: Vec<[String; 2]> = pairs
            .iter()
            .map(|pair| [pair.first.to_lowercase(), pair.second.to_lowercase()])
            .collect();
        let firsts = pairs.iter().map(|pair| pair.first);
        let firsts = firsts.chain(small.iter().map(|small| &*small[0])).collect();
        let mut pages: Vec<HashSet<&str>> = vec![HashSet::new(); pairs.len()];
        let mut in_small = pages.clone();
        for (at, asked) in to_read {
            let passage = &self.passages[at];
            let inside = inside_a_sentence(&passage.text, &firsts);
            for number in asked {
                let (pair, small) = (&pairs[number], &small[number]);
                let page = passage.spot.page();
                if names_it(&inside, pair.first, pair.second) {
                    pages[number].insert(page);
                } else if pair.with_a_type && names_it(&inside, &small[0], &small[1]) {
                    in_small[number].insert(page);
                }
            }
        }
        let enough = |(number, pair): (usize, &Pair<'_>)| {
            let (pages, in_small) = (pages[number].len(), in_small[number].len());
            if pair.with_a_type {
                pages >= WITH_A_TYPE && pages > in_small
            } else {
                pages >= WRITTEN_AS_A_NAME
            }
        };
        Ok(pairs.iter().enumerate().map(enough).collect())
    }

    /// The passages with these words next to each other.
    fn with_phrase(&self, phrase: &str) -> Result<Vec<usize>> {
        let read = || -> rusqlite::Result<Vec<usize>> {
            let mut read = self.db.prepare("SELECT rowid FROM f WHERE f MATCH ?1")?;
            let rows = read.query_map([phrase], |row| row.get::<_, i64>(0))?;
            rows.map(|at| at.map(|at| usize::try_from(at).unwrap_or(0)))
                .collect()
        };
        read().map_err(unreadable)
    }

    /// The passages where words that are neighbours in the question stand close together, with how
    /// much of the question that is: 1 for all neighbours.
    fn together(&self, rows: &[Shares]) -> Result<BTreeMap<usize, f64>> {
        let mut together = BTreeMap::new();
        let weight = |pair: &[Shares]| pair[0].weight + pair[1].weight;
        let all: f64 = rows.windows(2).map(weight).sum();
        for pair in rows.windows(2) {
            let mut close = Vec::new();
            for one in &pair[0].forms {
                // Both words written as one stand together too: it is a form of each.
                for other in &pair[1].forms {
                    close.push(format!("NEAR(\"{one}\" \"{other}\", {WORDS_APART})"));
                }
            }
            if close.is_empty() {
                continue;
            }
            for (at, _) in self.matches(&close.join(" OR "), UNRANKED)? {
                *together.entry(at).or_default() += weight(pair) / all;
            }
        }
        Ok(together)
    }

    /// The passages that match, each with `value`.
    fn matches(&self, query: &str, value: &str) -> Result<Vec<(usize, f64)>> {
        let read = || -> rusqlite::Result<Vec<(usize, f64)>> {
            let mut read = self
                .db
                .prepare(&format!("SELECT rowid, {value} FROM f WHERE f MATCH ?1"))?;
            let rows = read.query_map([query], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))?;
            rows.map(|row| row.map(|(at, rank)| (usize::try_from(at).unwrap_or(0), rank)))
                .collect()
        };
        read().map_err(unreadable)
    }
}

/// The passages that have one word of a question.
#[derive(Debug)]
struct Shares {
    /// The ways the word was looked for.
    forms: Vec<String>,
    /// The rarer the word, the more it counts.
    weight: f64,
    /// It is the type of a `Type.Member` in the question.
    is_type: bool,
    /// It is an API name, or the member in `Type.Member`.
    is_member: bool,
    by_passage: HashMap<usize, Share>,
}

#[derive(Debug)]
struct Share {
    rank: f64,
    in_title: bool,
}

/// What a passage shares with a question.
struct Score {
    rank: f64,
    /// How many of the words are in its title.
    titles: usize,
    /// Which of the words it has.
    has: Vec<bool>,
}

impl Score {
    fn none_of(words: usize) -> Self {
        Self {
            rank: 0.0,
            titles: 0,
            has: vec![false; words],
        }
    }
}

/// Two words of a question that can be the name of something.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pair<'a> {
    pub first: &'a str,
    pub second: &'a str,
    /// One of them is a type of the reference.
    pub with_a_type: bool,
}

/// Each two words that follow each other inside a sentence of `text`, by the first of them, where
/// that is one of `firsts`.
fn inside_a_sentence<'a>(text: &'a str, firsts: &HashSet<&str>) -> HashMap<&'a str, Vec<&'a str>> {
    let pieces: Vec<&str> = text.split_whitespace().collect();
    let mut inside: HashMap<&str, Vec<&str>> = HashMap::new();
    for three in pieces.windows(3) {
        if three[0].ends_with(|c: char| c.is_lowercase() || c == ',') {
            let first = three[1].trim_start_matches(|c: char| !c.is_alphanumeric());
            if !firsts.contains(first) {
                continue;
            }
            let second = three[2].split(|c: char| !c.is_alphanumeric()).next();
            let after = inside.entry(first).or_default();
            let second = second.unwrap_or_default();
            if !after.contains(&second) {
                after.push(second);
            }
        }
    }
    inside
}

/// Whether a text has these two words, as they are written, inside a sentence, where only a name
/// has capitals. One of something and several are the same name: `Game Pass` and `Game Passes`.
fn names_it(inside: &HashMap<&str, Vec<&str>>, first: &str, second: &str) -> bool {
    let mut after = inside.get(first).into_iter().flatten();
    after.any(|start| {
        let several = start.strip_prefix(second).or(second.strip_prefix(start));
        several.is_some_and(|rest| ["", "s", "es"].contains(&rest))
    })
}

/// How much of a question something has: 1 for all of it.
fn share_of(rows: &[Shares], has: &[bool]) -> f64 {
    share_of_these(rows.iter().zip(has), 0)
}

/// The same of these words. The `odd` rarest that it lacks don't count.
fn share_of_these<'a>(words: impl Iterator<Item = (&'a Shares, &'a bool)>, odd: usize) -> f64 {
    let (mut there, mut missing) = (0.0, Vec::new());
    for (row, has) in words {
        if *has {
            there += row.weight;
        } else {
            missing.push(row.weight);
        }
    }
    missing.sort_by(|a, b| b.total_cmp(a));
    let missing: f64 = missing.iter().skip(odd).sum();
    if there > 0.0 {
        there / (there + missing)
    } else {
        0.0
    }
}

/// A passage as the index gets it: its title, with names also in their single words, and its text.
fn indexed(passage: &Passage) -> (String, String) {
    let title = passage.title.join(" > ");
    let title = format!("{title} {}", apart(&title));
    (title, said(&passage.text))
}

/// Puts the passages in the search, and gives their words.
fn fill(db: &Connection, passages: &[Passage]) -> rusqlite::Result<Vocabulary> {
    let mut vocabulary = Vocabulary::new();
    db.execute_batch(
        "CREATE VIRTUAL TABLE f USING fts5(title, body, content='', tokenize='porter unicode61');
         BEGIN",
    )?;
    let mut add = db.prepare("INSERT INTO f(rowid, title, body) VALUES (?1, ?2, ?3)")?;
    for (at, passage) in passages.iter().enumerate() {
        let (title, body) = indexed(passage);
        let is_robloxs = passage.words == "roblox";
        // Everything of one source, or for Roblox's, of one page follows each other.
        let of = |passage: &Passage| -> String {
            let page = passage.spot.page();
            match passage.words == "roblox" {
                true => page.into(),
                false => page.split(':').next().unwrap_or_default().into(),
            }
        };
        let here = of(passage);
        for word in words(&title).chain(words(&body)) {
            let known = vocabulary.entry(word).or_default();
            let is_new =
                known.times == 0 || (known.last != at && of(&passages[known.last]) != here);
            known.pages += u32::from(is_new);
            known.times += 1;
            known.by_roblox += u32::from(is_robloxs);
            known.last = at;
        }
        add.execute((i64::try_from(at).unwrap_or(i64::MAX), title, body))?;
    }
    drop(add);
    db.execute_batch("COMMIT")?;
    Ok(vocabulary)
}

/// What one repository puts in the index. The time and the memory that a question takes follow
/// from these, so they are counted on what the index gets and not on the files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Size {
    /// Passages.
    pub parts: usize,
    /// Bytes of titles and text.
    pub bytes: usize,
    /// Words, each time that one is there.
    pub words: usize,
    /// Different words.
    pub different: usize,
}

/// How much each repository of `snapshot` puts in the index.
pub(crate) fn sizes(snapshot: &Snapshot, names: &Names) -> Result<BTreeMap<String, Size>> {
    let passages = passages(snapshot, names, Vec::new())?;
    let mut sizes: BTreeMap<String, (Size, HashSet<u64>)> = BTreeMap::new();
    for passage in &passages {
        let source = passage.spot.page().split(':').next().unwrap_or_default();
        let (size, different) = sizes.entry(source.into()).or_default();
        let (title, body) = indexed(passage);
        size.parts += 1;
        // Some of it is read again as it is written.
        size.bytes += title.len() + body.len().max(passage.text.len());
        for word in words(&title).chain(words(&body)) {
            size.words += 1;
            different.insert(crate::leaks::hash(&word));
        }
    }
    let counted = sizes.into_iter().map(|(source, (size, different))| {
        let different = different.len();
        (source, Size { different, ..size })
    });
    Ok(counted.collect())
}

/// Every passage of `snapshot`, with `findings` before them.
pub(crate) fn passages(
    snapshot: &Snapshot,
    names: &Names,
    findings: Vec<Passage>,
) -> Result<Vec<Passage>> {
    let mut passages = findings;
    read_pages(snapshot, &mut passages).map_err(unreadable)?;
    read_entries(snapshot, names, &mut passages).map_err(unreadable)?;
    Ok(passages)
}

fn read_pages(snapshot: &Snapshot, passages: &mut Vec<Passage>) -> rusqlite::Result<()> {
    // A page that repeats another one word for word would only be shown twice.
    let mut read = snapshot.db().prepare(
        "SELECT id, words, title, text, front_matter FROM record
         WHERE kind = 'page' AND same_text_as IS NULL ORDER BY id",
    )?;
    let mut rows = read.query([])?;
    while let Some(row) = rows.next()? {
        let (id, words, title, text): (String, String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        let front: Option<String> = row.get(4)?;
        let mut parts = sections(&title, &text);
        // What the page says it is about belongs to its beginning.
        if let Some(about) = front.as_deref().and_then(description) {
            if parts.first().is_none_or(|first| !first.headings.is_empty()) {
                parts.insert(0, Section::default());
            }
            parts[0].text = format!("{about}\n\n{}", parts[0].text);
        }
        for section in parts {
            passages.push(Passage {
                spot: Spot::Page {
                    record: id.clone(),
                    from: section.from,
                },
                words: words.clone(),
                title: std::iter::once(title.clone())
                    .chain(section.headings)
                    .collect(),
                text: section.text,
            });
        }
    }
    Ok(())
}

fn read_entries(
    snapshot: &Snapshot,
    names: &Names,
    passages: &mut Vec<Passage>,
) -> rusqlite::Result<()> {
    let mut read = snapshot.db().prepare(
        "SELECT summary, description, deprecation_message, symbol.kind, words
         FROM symbol JOIN record ON record.id = symbol.record WHERE symbol.id = ?1",
    )?;
    for at in 0..names.len() {
        let id = &names.get(at).id;
        let (texts, kind, words) = read.query_row([id], |row| {
            let texts: [Option<String>; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
            Ok((texts, row.get::<_, String>(3)?, row.get::<_, String>(4)?))
        })?;
        // An operator has no name to find it by.
        if kind == "math_operation" {
            continue;
        }
        let texts = texts.into_iter().flatten();
        let text: Vec<String> = texts.filter(|text| !text.trim().is_empty()).collect();
        let text = text.join("\n");
        let name = names.ask(at);
        let mut parts = sections(&name, &text);
        if parts.is_empty() {
            // A name alone can be what was asked for.
            parts.push(Section {
                headings: Vec::new(),
                from: 0,
                text,
            });
        }
        for section in parts {
            passages.push(Passage {
                spot: Spot::Entry {
                    record: names.get(at).record.clone(),
                    name: name.clone(),
                },
                words: words.clone(),
                title: std::iter::once(name.clone())
                    .chain(section.headings)
                    .collect(),
                text: section.text,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An index of these texts, all Roblox's, and `more` about cranes.
    fn index(texts: &[&str], more: usize) -> Index {
        let texts = texts.iter().map(|text| (*text).to_string());
        let more = (0..more).map(|n| format!("Crane {n} lifts crates."));
        let passages: Vec<Passage> = texts
            .chain(more)
            .map(|text| Passage {
                spot: Spot::Finding(0),
                words: "roblox".into(),
                title: Vec::new(),
                text,
            })
            .collect();
        let db = Connection::open_in_memory().unwrap();
        let vocabulary = fill(&db, &passages).unwrap();
        Index {
            db,
            passages,
            entries: HashMap::new(),
            titles: Vec::new(),
            vocabulary,
        }
    }

    /// A text with the two words as one fits, but not better for that being the rarer word. The word
    /// counts by how many texts have it either way.
    #[test]
    fn words_written_as_one_do_not_count_more_for_being_rare() {
        let texts = [
            "A barrelhead dries.",
            "A barrelhead leaks.",
            "One barrelhead.",
            "The barrel is here.",
            "A barrel leaks.",
        ];
        let index = index(&texts, 60);
        let of = |word: &str| index.shares(&[word.to_string()]).unwrap();
        let (barrel, one) = (of("barrel"), of("barrelhead"));
        assert!(barrel.weight > 1.0 && one.weight > 1.0);
        for question in ["barrel head", "barrel-head"] {
            let rows = index.rows(question, &mut Hits::default(), false).unwrap();
            let weight = index.rarity(texts.len());
            assert!((rows[0].weight - weight).abs() < 1e-9, "{question}");
            for (at, of) in [(0, &one), (3, &barrel)] {
                let rank = rows[0].by_passage[&at].rank;
                let wanted = of.by_passage[&at].rank / of.weight * weight;
                assert!((rank - wanted).abs() < 1e-9, "{question}: {rank}, {wanted}");
            }
        }
    }

    /// Nothing stands closer together than two words written as one.
    #[test]
    fn two_words_written_as_one_stand_together() {
        let texts = [
            "A barrelhead dries.",
            "A barrel head.",
            &format!("A barrel. {} A head.", "It leaks. ".repeat(20)),
            "One barrelhead.",
            "The barrelhead.",
        ];
        let index = index(&texts, 60);
        let rows = index
            .rows("barrel head", &mut Hits::default(), false)
            .unwrap();
        let together = index.together(&rows).unwrap();
        assert_eq!(together.keys().copied().collect::<Vec<_>>(), [0, 1, 3, 4]);
    }

    #[test]
    fn a_page_is_cut_at_headings_but_not_in_code() {
        let page = "Start\n\n# One\n\nFirst.\n\n```sh\n# not a heading\n```\n\n## Two\n\nSecond.\n\n# Three\n\n#nor this\n";
        let parts = sections("", page);
        let headings: Vec<String> = parts.iter().map(|p| p.headings.join(" > ")).collect();
        assert_eq!(headings, ["", "One", "One > Two", "Three"]);
        assert!(parts[1].text.contains("# not a heading"));
        for part in parts.iter().skip(1) {
            let there: String = page.chars().skip(part.from).collect();
            assert!(there.starts_with('#') && there.contains(part.text.trim()));
        }
    }

    #[test]
    fn a_long_section_is_cut_and_nothing_of_it_is_lost() {
        let line = "Ж long line of a page with a table in it\n";
        let page = format!("# Long\n{}\n{}", line.repeat(300), line.repeat(3));
        let parts = sections("", &page);
        assert!(parts.len() > 3);
        assert!(parts.iter().all(|part| part.text.len() < LONG_SECTION * 2));
        let text: String = parts.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(format!("# Long\n{text}"), page);
        for part in &parts[1..] {
            let there: String = page.chars().skip(part.from).collect();
            assert!(there.starts_with(&part.text));
        }
    }

    #[test]
    fn a_page_of_headings_gives_only_so_many_parts() {
        let page = format!(
            "# {}\n\n{}",
            "Long ".repeat(1_000),
            "## a\n\nb\n\n".repeat(5_000)
        );
        let parts = sections("", &page);
        assert!(parts.len() < MOST_HEADINGS + 50, "{}", parts.len());
        let longest = parts
            .iter()
            .flat_map(|part| &part.headings)
            .map(|of| of.chars().count());
        assert_eq!(longest.max(), Some(LONGEST_HEADING));
        // The end of it is there too.
        let last = parts.last().unwrap();
        assert!(page.chars().skip(last.from).collect::<String>() == last.text);
    }

    /// Each section repeats the headings above it, so long ones would make a small page large.
    #[test]
    fn copied_headings_have_a_limit() {
        let headings = |line: &str, title: &str| -> (usize, usize) {
            let page = line.repeat(400);
            let parts = sections(title, &page);
            let copied = parts.iter().flat_map(|part| &part.headings);
            let copied: usize = copied.map(String::len).sum();
            assert!(page.ends_with(&parts.last().unwrap().text));
            (parts.len(), copied)
        };
        let deep = format!("# {}\n## b\n\nc\n", "Long ".repeat(60));
        let (_, copied) = headings(&deep, "");
        assert!(copied < deep.len() * 400 + 2 * COPIED_HEADINGS, "{copied}");
        // A title is copied too.
        let (parts, _) = headings("## b\n\nc\n", &"Long ".repeat(60));
        assert!(parts < 60, "{parts}");
        let (parts, _) = headings("## b\n\nc\n", "Short");
        assert_eq!(parts, 400);
    }

    #[test]
    fn a_name_is_also_read_in_its_words() {
        assert_eq!(apart("GizmoService"), "Gizmo Service");
        assert_eq!(apart("GUIThing:DoIt2Now"), "GUI Thing:Do It2 Now");
    }

    #[test]
    fn only_halves_of_names_join_their_neighbour() {
        assert_eq!(joined("way", "Point", false).as_deref(), Some("waypoint"));
        assert_eq!(joined("set", "up", false).as_deref(), Some("setup"));
        assert_eq!(joined("plug", "in", false).as_deref(), Some("plugin"));
        assert_eq!(joined("data", "Store", false).as_deref(), Some("datastore"));
        for (first, second) in [
            ("a", "part"),
            ("up", "right"),
            ("t", "able"),
            ("drag", "on"),
        ] {
            assert_eq!(joined(first, second, false), None, "{first} {second}");
        }
        assert_eq!(joined("add", "on", true).as_deref(), Some("addon"));
    }

    #[test]
    fn the_ends_of_short_forms_are_not_words() {
        let question =
            "Why doesn't it work, and what's the player's 'tool'? They're off, can’t it?";
        let left = "Why it work, and what the player 'tool'? They off, it?";
        let words = |text: &str| pieces(text).map(String::from).collect::<Vec<_>>();
        assert_eq!(words(&without_short_forms(question)), words(left));
    }

    #[test]
    fn addresses_and_tags_are_not_what_a_page_says() {
        let text = "See [the plan](https://x.test/plan) <b class=\"loud\">now</b>, if 1 < 2.";
        let text = said(text);
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words, ["See", "[the", "plan", "now", ",", "if", "1", "2."]);
    }

    /// Of words that are as close, the one that is far more common is meant, and Roblox's words go
    /// before those of others.
    #[test]
    fn a_word_is_corrected_to_a_common_one() {
        let on_pages = |word: &str, times: usize, pages: usize, words: &str| {
            let page = |n| Passage {
                spot: Spot::Page {
                    record: format!("{words}:{word}{n}.md"),
                    from: 0,
                },
                words: words.into(),
                title: Vec::new(),
                text: format!("{word} ").repeat(times),
            };
            (0..pages).map(page).collect::<Vec<_>>()
        };
        let passages = [
            on_pages("sprocket", 5, 40, "roblox"),
            on_pages("sprockte", 5, 1, "roblox"),
            on_pages("sprockett", 90, 1, "roblox"),
            on_pages("sprocked", 5, 60, "community"),
            on_pages("trombone", 5, 5, "community"),
            on_pages("flywheel", 4, 3, "roblox"),
            on_pages("flywheel", 4, 3, "community"),
        ]
        .concat();
        let db = Connection::open_in_memory().unwrap();
        let vocabulary = fill(&db, &passages).unwrap();
        assert_eq!(
            (vocabulary["sprocket"].times, vocabulary["sprocket"].pages),
            (200, 40)
        );
        let index = Index {
            db,
            passages,
            entries: HashMap::new(),
            titles: Vec::new(),
            vocabulary,
        };
        assert_eq!(index.correction("sprockte"), Some("sprocket"));
        assert_eq!(index.correction("sprockettt"), Some("sprocket"));
        assert_eq!(index.correction("trombon"), Some("trombone"));
        assert_eq!(index.correction("umbrella"), None);
        // A word that pages have is only doubted when few do and it looks like a slip.
        for (asked, word, may_be) in [
            ("sprockte", "sprocket", true),
            ("sprockett", "sprocket", true),
            ("sprocked", "sprocket", true),
            ("sprocket", "sprockett", false),
            ("flywheel", "trombone", false),
        ] {
            assert_eq!(index.may_be_a_slip(asked, word), may_be, "{asked}");
        }
        // Neither the community's words nor Roblox's alone make this one common.
        assert_eq!(index.correction("flywhel"), Some("flywheel"));
    }

    /// Each answer reads all of the sections it shows, so code and long lines are cut too, and none
    /// of it is lost.
    #[test]
    fn a_section_is_only_so_long_whatever_it_is() {
        let line = "漢 oil ".repeat(LONGEST_SECTION / 5);
        for text in [
            format!("```\n{}```\n", "oil the spindle\n".repeat(4_000)),
            line.clone(),
            format!("a\n{line}\nb\n"),
        ] {
            let sections = sections("Care", &text);
            assert!(sections.len() > 1);
            let mut at = 0;
            for section in &sections {
                assert!(section.text.len() <= LONGEST_SECTION);
                assert_eq!(section.from, at);
                at += section.text.chars().count();
            }
            let all: String = sections.into_iter().map(|section| section.text).collect();
            assert_eq!(all, text);
        }
    }
}
