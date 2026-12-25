//! Spelling that is nearly right.

/// How many letters may differ: a quarter of them, at least one and at most five. Of a name with
/// three letters or fewer, only the capitals.
fn most_different(letters: usize) -> usize {
    if letters <= 3 {
        0
    } else {
        (letters / 4).min(5)
    }
}

/// The shortest word that can be a slip of another, and from where on any slip counts, in letters.
const SHORTEST_SLIP: usize = 5;
const LONG: usize = 8;

/// The candidates spelled nearly like `asked`, closest first, then by name.
pub(crate) fn closest<'a, T>(
    asked: &str,
    candidates: impl Iterator<Item = (&'a str, T)>,
) -> Vec<(&'a str, T)> {
    let small = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let asked = small(asked);
    let most = most_different(asked.len());
    let mut near: Vec<(usize, &str, T)> = candidates
        .filter(|(name, _)| name.chars().count().abs_diff(asked.len()) <= most)
        .filter_map(|(name, what)| {
            let steps = steps(&asked, &small(name), most)?;
            Some((steps, name, what))
        })
        .collect();
    near.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    near.into_iter()
        .map(|(_, name, what)| (name, what))
        .collect()
}

/// Whether `asked` looks like `word` with one slip: a letter left out or two swapped, and in a long
/// word any other. In a short one, another letter most often makes another word: `court`, `count`.
pub(crate) fn is_slip(asked: &str, word: &str) -> bool {
    let letters = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let (asked, word) = (letters(asked), letters(word));
    let sorted = |of: &[char]| {
        let mut of = of.to_vec();
        of.sort_unstable();
        of
    };
    asked.first() == word.first()
        && asked.len() >= SHORTEST_SLIP
        && steps(&asked, &word, 1) == Some(1)
        && (asked.len() >= LONG || word.len() > asked.len() || sorted(&asked) == sorted(&word))
}

/// How many letters to add, take out, change or swap with their neighbour to get from `a` to `b`,
/// when that is at most `most`. It looks only as far as that, because a question can have many
/// words and each is compared with every name.
fn steps(a: &[char], b: &[char], most: usize) -> Option<usize> {
    let too_many = most + 1;
    let mut before = vec![too_many; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).map(|j| j.min(too_many)).collect();
    let mut row = vec![too_many; b.len() + 1];
    for i in 1..=a.len() {
        // Further from the middle, the lengths alone differ by more than `most`.
        let (from, to) = (i.saturating_sub(most).max(1), (i + most).min(b.len()));
        row.fill(too_many);
        if i <= most {
            row[0] = i;
        }
        for j in from..=to {
            let differs = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + differs);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row[j] = best;
        }
        // A swap goes on from the row before the last one.
        if row.iter().chain(&last).all(|steps| *steps > most) {
            return None;
        }
        std::mem::swap(&mut before, &mut last);
        std::mem::swap(&mut last, &mut row);
    }
    Some(last[b.len()]).filter(|steps| *steps <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(asked: &str, names: &[&'static str]) -> Vec<&'static str> {
        let found = closest(asked, names.iter().map(|name| (*name, ())));
        found.into_iter().map(|(name, ())| name).collect()
    }

    #[test]
    fn counts_letters_added_taken_out_changed_and_swapped() {
        let within = |a: &str, b: &str, most| {
            steps(
                &a.chars().collect::<Vec<_>>(),
                &b.chars().collect::<Vec<_>>(),
                most,
            )
        };
        let count = |a, b| within(a, b, 9).unwrap();
        assert_eq!(count("widget", "widget"), 0);
        assert_eq!(count("widget", "wigdet"), 1);
        assert_eq!(count("widget", "wdget"), 1);
        assert_eq!(count("widget", "widgets"), 1);
        // Four letters changed and one taken out.
        assert_eq!(count("widget", "gizmo"), 5);
        assert_eq!(count("", "abc"), 3);
        for (a, b, exactly) in [
            ("widget", "gizmo", 5),
            ("widget", "wigdet", 1),
            ("abcdef", "badcfe", 3),
            ("gadget", "widget", 2),
            ("speeds", "peedsy", 2),
        ] {
            for most in 0..8 {
                let found = within(a, b, most);
                assert_eq!(found, (exactly <= most).then_some(exactly), "{a} {b}");
            }
        }
    }

    #[test]
    fn tells_a_slip_from_another_word() {
        for (asked, word) in [
            ("widgte", "widget"),
            ("wdget", "widget"),
            ("WIDGTE", "widget"),
            ("sprockett", "sprocket"),
            ("sprocked", "sprocket"),
        ] {
            assert!(is_slip(asked, word), "{asked}");
        }
        for (asked, word) in [
            ("widget", "widget"),
            // Short words that are right are often this close.
            ("widged", "widget"),
            ("widgets", "widget"),
            ("wdge", "wedge"),
            ("idget", "widget"),
            ("wigdte", "widget"),
        ] {
            assert!(!is_slip(asked, word), "{asked}");
        }
    }

    #[test]
    fn offers_only_what_is_close_the_closest_first() {
        let names = ["Widget", "widget", "Wigdets", "Gizmo", "Wid"];
        assert_eq!(near("WIDGET", &names), ["Widget", "widget"]);
        assert_eq!(near("Gizmos", &names), ["Gizmo"]);
        assert_eq!(near("wid", &names), ["Wid"]);
        assert!(near("wix", &names).is_empty(), "too short to guess");
        assert!(near("Workshop", &names).is_empty());
        assert_eq!(near("Façade", &["Facade"]), ["Facade"]);
    }
}
