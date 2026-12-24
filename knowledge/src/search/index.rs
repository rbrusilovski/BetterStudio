//! Which passages share the most words with a question.
//!
//! It compares words, not meaning, and runs on this computer alone. The index is made from the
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
/// must be rarer together than one passage in this many. "Script" alone isn't. In a snapshot
/// with fewer passages, one that no other has is enough.
const TELLING: f64 = 200.0;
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
/// A misspelled word is only read as one that is in the sources at least this often.
const COMMON: u32 = 20;
/// Two words of a question are also looked for as one when the sources write them so this often.
const WRITTEN_AS_ONE: u32 = 3;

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
    wake woke woken, wear wore worn, win won, write wrote written, axis axes, analysis analyses";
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
    /// Whether it has one of these names, as it is written.
    fn names_any(&self, names: &[String]) -> bool {
        let part_of_name = |c: char| c.is_alphanumeric() || c == '_';
        let has = |text: &str| {
            let mut words = text.split(|c| !part_of_name(c));
            words.any(|word| names.iter().any(|name| name == word))
        };
        self.title.iter().any(|title| has(title)) || has(&self.text)
    }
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
}

#[derive(Debug)]
pub(crate) struct Index {
    db: Connection,
    passages: Vec<Passage>,
    /// How often each word is in the sources.
    vocabulary: HashMap<String, u32>,
    ignored: HashSet<&'static str>,
}

/// The names in a question.
#[derive(Debug, Default)]
pub(crate) struct Named {
    /// For each API name, the entries of the reference that have it.
    pub entries: Vec<Vec<String>>,
    /// All of them as written, and other names such as `run_all`, for what BetterStudio wrote.
    pub written: Vec<String>,
}

fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    pieces(text).map(str::to_lowercase)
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

/// A page in parts that can be read alone: by heading, and in several where that is long.
pub(crate) fn sections(text: &str) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut under: Vec<(usize, String)> = Vec::new();
    let mut part = String::new();
    let (mut from, mut at, mut in_code) = (0, 0, false);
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
        let found = if in_code { None } else { heading(line) };
        if let Some((level, title)) = found {
            end(&mut part, &under, from);
            from = at;
            under.retain(|(above, _)| *above < level);
            under.push((level, title.to_string()));
        } else {
            part.push_str(line);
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
    /// Reads every passage of `snapshot`, and `findings` beside them.
    pub fn build(snapshot: &Snapshot, names: &Names, findings: Vec<Passage>) -> Result<Self> {
        let mut passages = findings;
        read_pages(snapshot, &mut passages).map_err(unreadable)?;
        read_entries(snapshot, names, &mut passages).map_err(unreadable)?;
        let mut vocabulary = HashMap::new();
        let db = Connection::open_in_memory().map_err(unreadable)?;
        fill(&db, &passages, &mut vocabulary).map_err(unreadable)?;
        Ok(Self {
            db,
            passages,
            vocabulary,
            ignored: IGNORED.split_whitespace().collect(),
        })
    }

    pub fn passage(&self, at: usize) -> &Passage {
        &self.passages[at]
    }

    /// The passages that share enough words with `question`, best first. `named` are the names in
    /// it: what they name is always there. `other_side` says which passages are about something
    /// else than it asks. The best community passage is among the first `page`.
    pub fn search(
        &self,
        question: &str,
        named: &Named,
        other_side: impl Fn(&Passage) -> bool,
        page: usize,
    ) -> Result<Hits> {
        let mut found = Hits::default();
        let rows = self.rows(question, &mut found)?;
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
                (page, best / PAGE_PASSAGES as f64 * share_of(&rows, &has, 0))
            })
            .collect();
        let rank = |at: usize| {
            let passage = &self.passages[at];
            let score = &scores[&at];
            let mut rank = score.rank * share_of(&rows, &score.has, 0).powf(1.5);
            // Ours aren't one page, so they don't lift each other.
            if !passage.spot.is_ours() {
                rank += lift[passage.spot.page()];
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
        let first_of_name: HashSet<usize> = named
            .entries
            .iter()
            .flat_map(|names| {
                let of_name = scores.keys().filter(|at| match &self.passages[**at].spot {
                    Spot::Entry { name, .. } => names.contains(name),
                    _ => false,
                });
                let mut of_name: Vec<(f64, usize)> = of_name.map(|at| (rank(*at), *at)).collect();
                of_name.sort_by(best_first);
                of_name.into_iter().take(PER_NAME).map(|(_, at)| at)
            })
            .collect();
        let odd = rows.len() / ONE_ODD_WORD_IN;
        let telling_from = TELLING.min(self.passages.len() as f64 / 2.0).ln();
        let telling = |score: &Score| {
            let shared = rows.iter().zip(&score.has).filter(|(_, has)| **has);
            shared.map(|(row, _)| row.weight).sum::<f64>() >= telling_from
        };
        let wanted = |at: usize, score: &Score| {
            let passage = &self.passages[at];
            let enough = share_of(&rows, &score.has, odd) >= ENOUGH;
            if passage.spot.is_ours() {
                (enough && telling(score)) || passage.names_any(&named.written)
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
        let about_it = |at: &usize| scores[at].titles >= titles || first_of_name.contains(at);
        let few = !ranked.is_empty() && ranked.len() < FEW;
        found.weak = few && !ranked.iter().any(|(_, at)| about_it(at));
        let (mut first, mut rest) = (Vec::new(), Vec::new());
        let mut of_page: HashMap<&str, usize> = HashMap::new();
        for (rank, at) in ranked {
            let of_page = of_page.entry(self.passages[at].spot.page()).or_default();
            *of_page += 1;
            let crowds = *of_page > PER_PAGE && !first_of_name.contains(&at);
            let list = if crowds || (few && !found.weak && !about_it(&at)) {
                &mut rest
            } else {
                &mut first
            };
            list.push((rank, at));
        }
        first.append(&mut rest);
        self.keep_a_place_for_the_community(&mut first, page);
        for (_, at) in ours.into_iter().chain(first) {
            let has = scores[&at].has.iter().zip(&found.words);
            found.hits.push(Hit {
                at,
                share: share_of(&rows, &scores[&at].has, 0),
                missing: has
                    .filter(|(has, _)| !**has)
                    .map(|(_, word)| word.clone())
                    .collect(),
            });
        }
        Ok(found)
    }

    /// Roblox's pages can fill the first `page` places. What the community says may differ, so its
    /// best passage gets the last of them, unless it fits less than half as well.
    fn keep_a_place_for_the_community(&self, ranked: &mut Vec<(f64, usize)>, page: usize) {
        let is_theirs = |(_, at): &(f64, usize)| self.passages[*at].words == "community";
        let Some(best) = ranked.iter().position(is_theirs) else {
            return;
        };
        if best >= page && page > 0 && ranked[best].0 * 2.0 >= ranked[page - 1].0 {
            let theirs = ranked.remove(best);
            ranked.insert(page - 1, theirs);
        }
    }

    /// Which passages have each word of `question`. What the words were goes in `found`.
    fn rows(&self, question: &str, found: &mut Hits) -> Result<Vec<Shares>> {
        let mut rows = Vec::new();
        let question = question.replace("'s", " ").replace("’s", " ");
        let all: Vec<&str> = pieces(&question).collect();
        for (at, piece) in all.iter().enumerate() {
            let asked = piece.to_lowercase();
            let ignored = asked.chars().count() < 2 || self.ignored.contains(asked.as_str());
            if ignored || found.words.contains(&asked) || found.words.len() == MOST_WORDS {
                continue;
            }
            let mut forms = self.forms(piece);
            let before = at
                .checked_sub(1)
                .map(|before| format!("{}{piece}", all[before]));
            let after = all.get(at + 1).map(|after| format!("{piece}{after}"));
            for both in [before, after].into_iter().flatten() {
                let both = both.to_lowercase();
                if self.is_written(&both, WRITTEN_AS_ONE) {
                    forms.push(both);
                }
            }
            let mut shares = self.shares(&forms)?;
            if shares.by_passage.is_empty() {
                let known = self.vocabulary.iter();
                let known = known.filter(|(_, count)| **count >= COMMON);
                let known = known.map(|(word, _)| (word.as_str(), ()));
                match near::closest(&asked, known).first() {
                    Some((word, ())) => {
                        shares = self.shares(&[(*word).to_string()])?;
                        found.read_as.push((asked.clone(), (*word).to_string()));
                    }
                    None => found.unknown.push(asked.clone()),
                }
            }
            found.words.push(asked);
            rows.push(shares);
        }
        Ok(rows)
    }

    fn is_written(&self, word: &str, times: u32) -> bool {
        self.vocabulary
            .get(word)
            .is_some_and(|count| *count >= times)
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
        for (one, many) in [("ex", "ices"), ("ix", "ices")] {
            forms.extend(small.strip_suffix(one).map(|word| format!("{word}{many}")));
            forms.extend(small.strip_suffix(many).map(|word| format!("{word}{one}")));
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
        for (at, rank) in self.matches(&any)? {
            let in_title = false;
            by_passage.insert(at, Share { rank, in_title });
        }
        for (at, _) in self.matches(&format!("title : ({any})"))? {
            if let Some(share) = by_passage.get_mut(&at) {
                share.in_title = true;
            }
        }
        let one_in = (self.passages.len() + 1) as f64 / (by_passage.len() as f64 + 0.5);
        Ok(Shares {
            forms: forms.to_vec(),
            weight: one_in.ln(),
            by_passage,
        })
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
                let others = pair[1].forms.iter().filter(|other| *other != one);
                close.extend(
                    others.map(|other| format!("NEAR(\"{one}\" \"{other}\", {WORDS_APART})")),
                );
            }
            if close.is_empty() {
                continue;
            }
            for (at, _) in self.matches(&close.join(" OR "))? {
                *together.entry(at).or_default() += weight(pair) / all;
            }
        }
        Ok(together)
    }

    /// The passages that match, with how well: higher is better.
    fn matches(&self, query: &str) -> Result<Vec<(usize, f64)>> {
        let read = || -> rusqlite::Result<Vec<(usize, f64)>> {
            let mut read = self
                .db
                .prepare("SELECT rowid, -bm25(f, 4.0, 1.0) FROM f WHERE f MATCH ?1")?;
            let rows = read.query_map([query], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))?;
            rows.map(|row| row.map(|(at, rank)| (usize::try_from(at).unwrap_or(0), rank)))
                .collect()
        };
        read().map_err(unreadable)
    }
}

/// The passages that have one word of a question.
struct Shares {
    /// The ways the word was looked for.
    forms: Vec<String>,
    /// The rarer the word, the more it counts.
    weight: f64,
    by_passage: HashMap<usize, Share>,
}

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

/// How much of a question something has: 1 for all of it. The `odd` rarest words that it lacks
/// don't count.
fn share_of(rows: &[Shares], has: &[bool], odd: usize) -> f64 {
    let (mut there, mut missing) = (0.0, Vec::new());
    for (row, has) in rows.iter().zip(has) {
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

fn fill(
    db: &Connection,
    passages: &[Passage],
    vocabulary: &mut HashMap<String, u32>,
) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE VIRTUAL TABLE f USING fts5(title, body, content='', tokenize='porter unicode61');
         BEGIN",
    )?;
    let mut add = db.prepare("INSERT INTO f(rowid, title, body) VALUES (?1, ?2, ?3)")?;
    for (at, passage) in passages.iter().enumerate() {
        let title = passage.title.join(" > ");
        let title = format!("{title} {}", apart(&title));
        let body = said(&passage.text);
        for word in words(&title).chain(words(&body)) {
            *vocabulary.entry(word).or_default() += 1;
        }
        add.execute((i64::try_from(at).unwrap_or(i64::MAX), title, body))?;
    }
    drop(add);
    db.execute_batch("COMMIT")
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
        let mut parts = sections(&text);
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
        let mut parts = sections(&text);
        if parts.is_empty() {
            // A name alone can be what was asked for.
            parts.push(Section {
                headings: Vec::new(),
                from: 0,
                text,
            });
        }
        let name = names.ask(at);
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

    #[test]
    fn a_page_is_cut_at_headings_but_not_in_code() {
        let page = "Start\n\n# One\n\nFirst.\n\n```sh\n# not a heading\n```\n\n## Two\n\nSecond.\n\n# Three\n\n#nor this\n";
        let parts = sections(page);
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
        let parts = sections(&page);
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
    fn a_name_is_also_read_in_its_words() {
        assert_eq!(apart("GizmoService"), "Gizmo Service");
        assert_eq!(apart("GUIThing:DoIt2Now"), "GUI Thing:Do It2 Now");
    }

    #[test]
    fn addresses_and_tags_are_not_what_a_page_says() {
        let text = "See [the plan](https://x.test/plan) <b class=\"loud\">now</b>, if 1 < 2.";
        let text = said(text);
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words, ["See", "[the", "plan", "now", ",", "if", "1", "2."]);
    }
}
