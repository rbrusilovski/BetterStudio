//! Which passages share the most words with a question.
//!
//! It compares words, not meaning, and runs on this computer alone. The index is made from the
//! snapshot, in memory only, and holds nothing of the engine data (row 3b).

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::error::Result;
use crate::lookup::names::Names;
use crate::lookup::near;
use crate::store::{Snapshot, unreadable};

/// A section longer than this is cut at the next empty line, and at any line at half as much more.
const LONG_SECTION: usize = 2_000;
/// How much of a question a passage must share, with each word counted by how rare it is.
const ENOUGH: f64 = 0.6;
/// What a word counts when only a word that goes with it is there, as `everyday-words.json` says.
const RELATED_WORD: f64 = 0.8;
/// With fewer passages than this that share enough, chance is likely, so this many of the words
/// must be in the title too.
const FEW: usize = 5;
const TITLE_WORDS: usize = 2;
/// How many passages of one page to show.
const PER_PAGE: usize = 2;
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

/// Where a passage is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spot {
    /// In a page, from this character on.
    Page { record: String, from: usize },
    /// The written text about one name of the engine reference.
    Entry { record: String, name: String },
    /// One of our findings, by its place in the list.
    Finding(usize),
}

impl Spot {
    /// The record it is in.
    pub fn page(&self) -> &str {
        match self {
            Spot::Page { record, .. } => record,
            Spot::Entry { record, .. } => record,
            Spot::Finding(_) => "",
        }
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

/// A passage that shares enough words with a question.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hit {
    /// Its place in [`Index::passage`].
    pub at: usize,
    /// The question's words that are neither in it nor in a related form.
    pub missing: Vec<String>,
}

/// What a question gave.
#[derive(Debug, Default)]
pub(crate) struct Hits {
    /// Best first.
    pub hits: Vec<Hit>,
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
    related: HashMap<String, Vec<String>>,
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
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
        match tag.find('>').filter(|_| is_tag) {
            Some(end) => rest = &tag[end + 1..],
            None => rest = tag,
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
#[derive(Debug, PartialEq, Eq)]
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
        let groups: HashMap<String, String> =
            serde_json::from_str(include_str!("everyday-words.json"))
                .expect("a test reads this file too");
        let mut related = HashMap::new();
        for (everyday, theirs) in &groups {
            for word in everyday.split(' ') {
                let theirs = theirs.split(' ').filter(|other| *other != word);
                related.insert(word.to_string(), theirs.map(String::from).collect());
            }
        }
        Ok(Self {
            db,
            passages,
            vocabulary,
            ignored: IGNORED.split_whitespace().collect(),
            related,
        })
    }

    pub fn passage(&self, at: usize) -> &Passage {
        &self.passages[at]
    }

    /// The passages that share enough words with `question`, best first. `named` are the entries of
    /// the engine reference that it names, and `other_side` says which passages are about something
    /// else than it asks.
    pub fn search(
        &self,
        question: &str,
        named: &[&str],
        other_side: impl Fn(&Passage) -> bool,
    ) -> Result<Hits> {
        let mut found = Hits::default();
        let mut rows: Vec<Shares> = Vec::new();
        for asked in words(&question.replace("'s", " ").replace("’s", " ")) {
            let ignored = asked.chars().count() < 2 || self.ignored.contains(asked.as_str());
            if ignored || found.words.contains(&asked) || found.words.len() == MOST_WORDS {
                continue;
            }
            let mut shares = self.shares(&asked)?;
            if shares.by_passage.is_empty() {
                let known = self
                    .vocabulary
                    .iter()
                    .filter(|(_, count)| **count >= COMMON);
                let known = known.map(|(word, _)| (word.as_str(), ()));
                match near::closest(&asked, known).first() {
                    Some((word, ())) => {
                        shares = self.shares(word)?;
                        found.read_as.push((asked.clone(), (*word).to_string()));
                    }
                    None => found.unknown.push(asked.clone()),
                }
            }
            found.words.push(asked);
            rows.push(shares);
        }
        let total: f64 = rows.iter().map(|shares| shares.weight).sum();
        if total <= 0.0 {
            return Ok(found);
        }
        let mut scores: HashMap<usize, Score> = HashMap::new();
        // For each page, how much of the question it has anywhere.
        let mut pages: HashMap<&str, HashMap<usize, f64>> = HashMap::new();
        for (number, shares) in rows.iter().enumerate() {
            for (at, share) in &shares.by_passage {
                let score = scores.entry(*at).or_default();
                score.rank += share.rank;
                score.covered += share.covered * shares.weight;
                score.titles += usize::from(share.in_title);
                let page = pages.entry(self.passages[*at].spot.page()).or_default();
                let best = page.entry(number).or_default();
                *best = best.max(share.covered * shares.weight);
            }
        }
        let mut by_page: HashMap<&str, Vec<f64>> = HashMap::new();
        for (at, score) in &scores {
            let page = self.passages[*at].spot.page();
            by_page.entry(page).or_default().push(score.rank);
        }
        let lift: HashMap<&str, f64> = by_page
            .into_iter()
            .map(|(page, mut ranks)| {
                ranks.sort_by(|a, b| b.total_cmp(a));
                let best: f64 = ranks.iter().take(PAGE_PASSAGES).sum();
                let covered: f64 = pages[page].values().sum::<f64>() / total;
                (page, best / PAGE_PASSAGES as f64 * covered)
            })
            .collect();
        // Added up in another order, the last digits differ, and enough must stay enough.
        let enough = |score: &Score| score.covered / total >= ENOUGH - 1e-9;
        let few = scores.values().filter(|score| enough(score)).count() < FEW;
        let titles = TITLE_WORDS.min(rows.len());
        let is_named = |at: usize| match &self.passages[at].spot {
            Spot::Entry { name, .. } => named.contains(&name.as_str()),
            _ => false,
        };
        let mut ranked: Vec<(f64, usize)> = scores
            .iter()
            .filter(|(at, score)| {
                enough(score) && (!few || score.titles >= titles || is_named(**at))
            })
            .map(|(at, score)| {
                let passage = &self.passages[*at];
                let mut rank = score.rank * (score.covered / total).powf(1.5);
                // Findings aren't one page, so they don't lift each other.
                if !matches!(passage.spot, Spot::Finding(_)) {
                    rank += lift[passage.spot.page()];
                }
                if passage.words == "community" {
                    rank *= COMMUNITY;
                }
                if passage.spot.page().contains("/videos/") {
                    rank *= TALK;
                }
                if is_named(*at) {
                    rank *= NAMED;
                }
                if other_side(passage) {
                    rank *= OTHER_SIDE;
                }
                (rank, *at)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut shown: HashMap<&str, usize> = HashMap::new();
        for (_, at) in ranked {
            let spot = &self.passages[at].spot;
            let of_page = shown.entry(spot.page()).or_default();
            *of_page += 1;
            if *of_page > PER_PAGE && !matches!(spot, Spot::Finding(_)) {
                continue;
            }
            let lacks = |number: &usize| !rows[*number].by_passage.contains_key(&at);
            let missing = (0..rows.len()).filter(lacks);
            found.hits.push(Hit {
                at,
                missing: missing.map(|number| found.words[number].clone()).collect(),
            });
        }
        Ok(found)
    }

    /// Which passages have `word` or one that goes with it.
    fn shares(&self, word: &str) -> Result<Shares> {
        let mut by_passage: HashMap<usize, Share> = HashMap::new();
        let mut with_word = 0;
        let none = Vec::new();
        let related = self.related.get(word).unwrap_or(&none);
        for (number, form) in std::iter::once(word)
            .chain(related.iter().map(String::as_str))
            .enumerate()
        {
            for (at, rank) in self.matches(&format!("\"{form}\""))? {
                let share = by_passage.entry(at).or_insert(Share {
                    rank: 0.0,
                    covered: if number == 0 { 1.0 } else { RELATED_WORD },
                    in_title: false,
                });
                share.rank += rank;
            }
            if number == 0 {
                with_word = by_passage.len();
            }
            for (at, _) in self.matches(&format!("title : \"{form}\""))? {
                if let Some(share) = by_passage.get_mut(&at) {
                    share.in_title = true;
                }
            }
        }
        let common = if related.is_empty() {
            with_word
        } else {
            with_word.max(by_passage.len() / 2)
        };
        Ok(Shares {
            weight: ((self.passages.len() + 1) as f64 / (common as f64 + 0.5))
                .ln()
                .max(0.0),
            by_passage,
        })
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
    /// The rarer the word, the more it counts.
    weight: f64,
    by_passage: HashMap<usize, Share>,
}

struct Share {
    rank: f64,
    covered: f64,
    in_title: bool,
}

#[derive(Default)]
struct Score {
    rank: f64,
    covered: f64,
    titles: usize,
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
        "SELECT id, words, title, text FROM record
         WHERE kind = 'page' AND same_text_as IS NULL ORDER BY id",
    )?;
    let mut rows = read.query([])?;
    while let Some(row) = rows.next()? {
        let (id, words, title, text): (String, String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        for section in sections(&text) {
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
