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

/// The candidates spelled nearly like `asked`, closest first, then by name.
pub(super) fn closest<'a, T>(
    asked: &str,
    candidates: impl Iterator<Item = (&'a str, T)>,
) -> Vec<(&'a str, T)> {
    let small = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let asked = small(asked);
    let most = most_different(asked.len());
    let mut near: Vec<(usize, &str, T)> = candidates
        .filter(|(name, _)| name.chars().count().abs_diff(asked.len()) <= most)
        .filter_map(|(name, what)| {
            let steps = steps(&asked, &small(name));
            (steps <= most).then_some((steps, name, what))
        })
        .collect();
    near.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    near.into_iter()
        .map(|(_, name, what)| (name, what))
        .collect()
}

/// How many letters to add, take out, change or swap with their neighbour to get from `a` to `b`.
fn steps(a: &[char], b: &[char]) -> usize {
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let differs = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + differs);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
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
        let count = |a: &str, b: &str| {
            steps(
                &a.chars().collect::<Vec<_>>(),
                &b.chars().collect::<Vec<_>>(),
            )
        };
        assert_eq!(count("widget", "widget"), 0);
        assert_eq!(count("widget", "wigdet"), 1);
        assert_eq!(count("widget", "wdget"), 1);
        assert_eq!(count("widget", "widgets"), 1);
        // Four letters changed and one taken out.
        assert_eq!(count("widget", "gizmo"), 5);
        assert_eq!(count("", "abc"), 3);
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
