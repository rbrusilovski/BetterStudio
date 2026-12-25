//! Joins what the word search found with what is alike in meaning (roadmap 2H).
//!
//! Three lists are joined by the place of each passage in them: the word search's own, a plain one
//! of passages with any of the words, and the model's. The word search's first passages stay, and
//! the others are filled from the joined list. The trial of 2H measured this way of joining, with
//! these numbers (`docs/survey/2H-search-by-meaning/`), so changing one means measuring again.

use std::collections::{BTreeMap, HashSet};

use betterstudio_text_meaning::alike;
use rusqlite::Connection;

use super::index::{Index, Passage, is_ignored};
use crate::error::Result;
use crate::meaning::Prepared;
use crate::store::unreadable;

/// When not even the nearest passage is this much alike, meaning adds nothing.
const LEAST_ALIKE: f32 = 0.54;
/// How many of the word search's first passages stay.
const KEPT: usize = 2;
/// How many passages of the plain list and of the model's are looked at.
const LISTED: usize = 300;
/// How far down each list counts, and how much a list counts for its passage with number `n`:
/// `weight / (FLAT + n)`.
const DEPTH: usize = 100;
const FLAT: f64 = 10.0;
const WORD_SEARCH: f64 = 1.0;
const ANY_WORD: f64 = 1.0;
const MEANING: f64 = 2.0;

/// The passages with the words that they are written in, for the plain list.
#[derive(Debug)]
pub(crate) struct AnyWord(Connection);

impl AnyWord {
    pub fn of(passages: &[Passage]) -> Result<Self> {
        let fill = || -> rusqlite::Result<Connection> {
            let db = Connection::open_in_memory()?;
            db.execute_batch(
                "CREATE VIRTUAL TABLE f
                 USING fts5(title, body, content='', tokenize='porter unicode61');
                 BEGIN",
            )?;
            let mut add = db.prepare("INSERT INTO f(rowid, title, body) VALUES (?1, ?2, ?3)")?;
            for (at, passage) in passages.iter().enumerate() {
                let at = i64::try_from(at).unwrap_or(i64::MAX);
                add.execute((at, passage.title.join(" > "), &passage.text))?;
            }
            drop(add);
            db.execute_batch("COMMIT")?;
            Ok(db)
        };
        fill().map(Self).map_err(unreadable)
    }

    /// The passages with any word of `question` that says something, best first.
    fn find(&self, question: &str) -> Result<Vec<usize>> {
        let mut any = String::new();
        let mut seen = HashSet::new();
        for word in words(&question.to_lowercase()) {
            if !is_ignored(word) && seen.insert(word) {
                any.push_str(if any.is_empty() { "\"" } else { " OR \"" });
                any.push_str(word);
                any.push('"');
            }
        }
        if any.is_empty() {
            return Ok(Vec::new());
        }
        let read = || -> rusqlite::Result<Vec<usize>> {
            let mut read = self.0.prepare(
                "SELECT rowid FROM f WHERE f MATCH ?1 ORDER BY bm25(f, 3.0, 1.0), rowid LIMIT ?2",
            )?;
            let rows = read.query_map((any, LISTED as i64), |row| row.get::<_, i64>(0))?;
            rows.map(|at| at.map(|at| usize::try_from(at).unwrap_or(0)))
                .collect()
        };
        read().map_err(unreadable)
    }
}

/// The words of `text` without the ends of `it's` and such.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut ends = false;
    let in_word = |c: char| c.is_alphanumeric() || c == '_';
    text.split_inclusive(move |c| !in_word(c))
        .filter_map(move |piece| {
            let word = piece.trim_end_matches(|c| !in_word(c));
            let is_end = std::mem::replace(&mut ends, piece.ends_with(['\'', '’']));
            (!word.is_empty() && !is_end).then_some(word)
        })
}

/// The first passages for `question` when meaning counts too, at most `room`. `hits` are the word
/// search's, best first, and it showed the first `shown` of them. Nothing when no passage is alike
/// enough. BetterStudio's own findings are never among them: only words bring those up.
pub(super) fn first(
    index: &Index,
    any_word: &AnyWord,
    prepared: &Prepared,
    question: &str,
    hits: &[usize],
    shown: usize,
    room: usize,
) -> Result<Option<Vec<usize>>> {
    let asked = prepared.model.of(question);
    let numbers = prepared.numbers.iter().enumerate();
    let mut nearest: Vec<(f32, usize)> = numbers.map(|(at, of)| (alike(of, &asked), at)).collect();
    nearest.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    nearest.truncate(LISTED);
    let theirs = |at: &usize| !index.passage(*at).spot.is_ours();
    nearest.retain(|(_, at)| theirs(at));
    if nearest
        .first()
        .is_none_or(|(alike, _)| *alike < LEAST_ALIKE)
    {
        return Ok(None);
    }
    let nearest: Vec<usize> = nearest.into_iter().map(|(_, at)| at).collect();
    let mut any_word = any_word.find(question)?;
    any_word.retain(theirs);
    let ranked = joined(&[
        (hits, WORD_SEARCH),
        (&any_word, ANY_WORD),
        (&nearest, MEANING),
    ]);
    let page = |at: usize| index.passage(at).spot.page();
    let mut first: Vec<usize> = hits[..shown.min(KEPT)].to_vec();
    // One of each page.
    let mut pages: HashSet<&str> = first.iter().map(|at| page(*at)).collect();
    for at in ranked {
        if first.len() >= room {
            break;
        }
        if pages.insert(page(at)) {
            first.push(at);
        }
    }
    Ok(Some(first))
}

/// All passages in these lists, best first, each list with how much it counts.
fn joined(lists: &[(&[usize], f64)]) -> Vec<usize> {
    let mut scores: BTreeMap<usize, f64> = BTreeMap::new();
    for (list, weight) in lists {
        for (place, at) in list.iter().take(DEPTH).enumerate() {
            *scores.entry(*at).or_default() += weight / (FLAT + place as f64);
        }
    }
    let mut ranked: Vec<(usize, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().map(|(at, _)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_short_forms_are_no_words() {
        let words: Vec<&str> = words("why doesn't it's _x9 ('door')? o’clock").collect();
        assert_eq!(words, ["why", "doesn", "it", "_x9", "o"]);
    }

    #[test]
    fn a_passage_high_in_two_lists_goes_before_one_first_in_one() {
        let ranked = joined(&[(&[1, 2, 3], 1.0), (&[4, 2], 1.0), (&[], 2.0)]);
        assert_eq!(ranked, [2, 1, 4, 3]);
        let far: Vec<usize> = (0..150).collect();
        assert_eq!(joined(&[(&far, 1.0)]).len(), DEPTH);
    }
}
