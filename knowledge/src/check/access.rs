//! Who may use what the reference has, and where.
//!
//! Security, `ReadOnly`, `NotScriptable` and `NotCreatable` are facts in the reference, so going
//! against one is a mistake. That something only works on the client or on the server stands nowhere
//! but in Roblox's sentences. Those are looked for by their words, and what is found is `unsure`,
//! with the sentence: whoever asks can read it.

use super::judge::engine_data;
use super::{Reason, ScriptKind};
use crate::error::Result;
use crate::lookup::names::{At, Names};
use crate::store::{Snapshot, unreadable};

/// What stands against a use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Against {
    pub reason: Reason,
    /// Roblox's own word for it in the reference, or its sentence.
    pub mark: String,
}

/// Which side of a running game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Client,
    Server,
}

/// What stands against using `at` in a script of this kind, or against setting it.
pub(super) fn against(
    snapshot: &Snapshot,
    names: &Names,
    at: At,
    sets: bool,
    kind: Option<ScriptKind>,
) -> Result<Option<Against>> {
    let is = names.get(at).kind.as_str();
    let found = |reason, mark: &str| {
        Ok(Some(Against {
            reason,
            mark: mark.into(),
        }))
    };
    if sets && !["property", "callback"].contains(&is) {
        return found(Reason::ReadOnly, "");
    }
    let tagged = |tag| has_tag(snapshot, names, at, tag);
    if sets && tagged("ReadOnly")? {
        return found(Reason::ReadOnly, "ReadOnly");
    }
    // Reading it can still give a child with that name, which is another thing altogether.
    if !sets && tagged(NOT_SCRIPTABLE)? {
        return found(Reason::MaybeNotAllowed, NOT_SCRIPTABLE);
    }
    let security = engine_data(snapshot, names, at, "security")?.unwrap_or_default();
    // One for all of it, or for a property one for each.
    let level = |field| {
        let level = security.get(field).unwrap_or(&security);
        level.as_str().unwrap_or(OPEN)
    };
    let level_here = level(if sets { "write" } else { "read" });
    match level_here {
        OPEN => {}
        "PluginSecurity" => match kind {
            Some(ScriptKind::Plugin) => {}
            Some(ScriptKind::Server | ScriptKind::Client) => {
                return found(Reason::PluginOnly, level_here);
            }
            Some(ScriptKind::Module) | None => return found(Reason::MaybeNotAllowed, level_here),
        },
        "RobloxScriptSecurity" | "RobloxEngineSecurity" | "NotAccessibleSecurity" => {
            let reason = match sets && level("read") == OPEN {
                true => Reason::ReadOnly,
                false => Reason::NotForScripts,
            };
            return found(reason, level_here);
        }
        // The reference doesn't say whether a plugin has the others.
        _ => match kind {
            Some(ScriptKind::Server | ScriptKind::Client) => {
                return found(Reason::NotForScripts, level_here);
            }
            _ => return found(Reason::MaybeNotAllowed, level_here),
        },
    }
    if tagged(NOT_SCRIPTABLE)? {
        return found(Reason::NotForScripts, NOT_SCRIPTABLE);
    }
    let owner = names.get(at).owner;
    if sets && names.get(owner).kind == "datatype" && !is_filled_by_setting(snapshot, names, owner)?
    {
        return found(Reason::MaybeReadOnly, "");
    }
    // What a plugin does at the side of a running game is another matter. An enum works everywhere: its
    // text is about what uses it.
    let has_sides = ["class", "property", "event", "method", "callback"].contains(&is);
    if kind == Some(ScriptKind::Plugin) || !has_sides {
        return Ok(None);
    }
    let runs_on = match kind {
        Some(ScriptKind::Client) => Some(Side::Client),
        Some(ScriptKind::Server) => Some(Side::Server),
        _ => None,
    };
    match only_on(snapshot, names, at, sets)? {
        Some((side, sentence)) if runs_on != Some(side) => found(Reason::MaybeWrongSide, &sentence),
        _ => Ok(None),
    }
}

/// What everybody may use.
const OPEN: &str = "None";

/// The tag of a property that only the Properties window has.
pub(super) const NOT_SCRIPTABLE: &str = "NotScriptable";

/// Whether no script can create an object of `class`.
pub(super) fn is_not_creatable(snapshot: &Snapshot, names: &Names, class: At) -> Result<bool> {
    has_tag(snapshot, names, class, "NotCreatable")
}

fn has_tag(snapshot: &Snapshot, names: &Names, at: At, tag: &str) -> Result<bool> {
    let tags = engine_data(snapshot, names, at, "tags")?;
    let tags = tags.as_ref().and_then(serde_json::Value::as_array);
    Ok(tags.is_some_and(|tags| tags.iter().any(|one| one == tag)))
}

/// Whether a value of `datatype` can be changed, as far as the reference shows it: when nothing that
/// makes one takes anything, setting is the only way to put something in it.
fn is_filled_by_setting(snapshot: &Snapshot, names: &Names, datatype: At) -> Result<bool> {
    let mut has_one = false;
    for at in names.members(datatype).iter().copied() {
        if names.get(at).kind == "constructor" {
            let takes = engine_data(snapshot, names, at, "parameters")?;
            if takes
                .as_ref()
                .and_then(serde_json::Value::as_array)
                .is_none_or(|takes| !takes.is_empty())
            {
                return Ok(false);
            }
            has_one = true;
        }
    }
    Ok(has_one)
}

/// The side that Roblox's text says `at` only works on, with the sentence that says so.
fn only_on(
    snapshot: &Snapshot,
    names: &Names,
    at: At,
    sets: bool,
) -> Result<Option<(Side, String)>> {
    let text: String = (snapshot.db())
        .query_row(
            "SELECT coalesce(summary, '') || '\n\n' || coalesce(description, '')
             FROM symbol WHERE id = ?1",
            [&names.get(at).id],
            |row| row.get(0),
        )
        .map_err(unreadable)?;
    let entry = names.get(at);
    let class = (entry.kind == "class").then_some(entry.name.as_str());
    for sentence in sentences(&text) {
        let Some((side, only_to_set)) = side_in(&sentence, class) else {
            continue;
        };
        if sets || !only_to_set || entry.kind != "property" {
            return Ok(Some((side, sentence)));
        }
    }
    Ok(None)
}

/// The sentences of a text in Markdown, each on one line. Code blocks are left out.
fn sentences(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut goes_on = false;
    let mut in_code = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_code = !in_code;
            goes_on = false;
            continue;
        }
        if in_code {
            continue;
        }
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        goes_on &= !line.is_empty() && item.is_none();
        let line = item.unwrap_or(line);
        // Tables are in HTML.
        for (number, piece) in line.split(['<', '>']).enumerate() {
            goes_on &= number == 0;
            for word in piece.split_whitespace() {
                match found.last_mut() {
                    Some(sentence) if goes_on => {
                        sentence.push(' ');
                        sentence.push_str(word);
                    }
                    _ => found.push(word.into()),
                }
                goes_on = !word.ends_with(['.', '!', '?']);
            }
        }
    }
    found
}

/// What a use can be called in a sentence that limits it.
const USES: [&str; 25] = [
    "set",
    "assigned",
    "assign",
    "called",
    "call",
    "used",
    "use",
    "invoked",
    "connected",
    "accessed",
    "implemented",
    "defined",
    "available",
    "works",
    "work",
    "fires",
    "fired",
    "valid",
    "awarded",
    "done",
    "prompting",
    "returns",
    "succeed",
    "reference",
    "read",
];

/// Those of them that leave reading alone.
const SETS: [&str; 3] = ["set", "assigned", "assign"];

/// How far from `only` the side can stand, in words: "only be used in a client script".
const MOST_BETWEEN: usize = 13;

/// The same after "cannot be set", where what follows sooner is about something else.
const MOST_AFTER_NOT: usize = 5;

/// The side that a sentence says something only works on, and whether only setting it is meant.
/// `class` is the class that the sentence should be about: a class's text also says such things of
/// others.
fn side_in(sentence: &str, class: Option<&str>) -> Option<(Side, bool)> {
    let words = words(sentence);
    let opens = ["note", "that", "however", "currently", ","];
    let skipped = words.iter().take_while(|word| opens.contains(&&***word));
    let words = &words[skipped.count()..];
    let word = |at: usize| words.get(at).map_or("", String::as_str);
    // "On the server, it only …" says what happens there, not that it is the only place.
    if ["when", "if", "for", "on", "in", "while", "unless"].contains(&word(0)) {
        return None;
    }
    let subjects = [
        "method", "function", "event", "property", "service", "api", "object", "callback", "call",
        "is", "can", "must", "should", "may",
    ];
    if word(0) == "this" && !subjects.contains(&word(1)) {
        return None;
    }
    if let Some(class) = class.map(str::to_lowercase) {
        let is_itself = |at: usize| {
            word(at) == class
                || word(at).strip_prefix("class.") == Some(&class)
                || word(at) == "this" && ["service", "object"].contains(&word(at + 1))
        };
        if !(0..words.len()).any(is_itself) {
            return None;
        }
    }
    (0..words.len()).find_map(|at| {
        let next = word(at + 1);
        match word(at) {
            // "a server-only method"
            only @ ("server-only" | "client-only")
                if at > 0 && ["a", "this", "is"].contains(&word(at - 1)) =>
            {
                side_of(only.trim_end_matches("-only")).map(|side| (side, false))
            }
            // "is client-side only, …"
            one if next == "only" => {
                let ends = ["", ",", "and", "as", "so", "but"].contains(&word(at + 2));
                side_of(one).filter(|_| ends).map(|side| (side, false))
            }
            "only" | "must" => {
                let fails = ["throws", "errors", "fails", "not"];
                if next == "not" || at > 0 && fails.contains(&word(at - 1)) {
                    return None;
                }
                let before = &words[at.saturating_sub(4)..at];
                let after = &words[at + 1..words.len().min(at + 1 + MOST_BETWEEN)];
                after_only(before, after)
            }
            // "cannot be set using a client script"
            not @ ("can't" | "cannot" | "not") => {
                let use_at = at + 1 + usize::from(next == "be");
                if not == "not" && next != "be" || !USES.contains(&word(use_at)) {
                    return None;
                }
                let after = (use_at + 1..=use_at + MOST_AFTER_NOT)
                    .take_while(|at| word(*at) != SCRIPT)
                    .find_map(|at| Some((at, side_of(word(at))?)));
                // "on the client for another player" is only about those.
                let (at, side) = after?;
                let is_all = !["for", "if", "when", "unless"].contains(&word(at + 1));
                let other = match side {
                    Side::Client => Side::Server,
                    Side::Server => Side::Client,
                };
                is_all.then_some((other, SETS.contains(&word(use_at))))
            }
            _ => None,
        }
    })
}

/// The side in what follows "only" or "must", if it is where something can be used.
fn after_only(before: &[String], after: &[String]) -> Option<(Side, bool)> {
    let is_client = |word: &String| side_of(word) == Some(Side::Client);
    for (at, word) in after.iter().enumerate() {
        let next = after.get(at + 1).map_or("", String::as_str);
        // "only if the server …", but "only work if called from the server".
        if word == "not" || word == "if" && !["called", "used"].contains(&next) {
            return None;
        }
        let side = match side_of(word) {
            // A `Script` runs on the server, unless its `RunContext` is named after it.
            None if word == SCRIPT && !after[at..].iter().any(is_client) => Some(Side::Server),
            side => side,
        };
        let Some(side) = side else { continue };
        let between = &after[..at];
        let is_a_use = |word: &&String| USES.contains(&word.as_str());
        let used = (between.iter().find(is_a_use)).or_else(|| before.iter().find(is_a_use))?;
        let nearest = &between[at.saturating_sub(6)..];
        let is_a_place = nearest
            .iter()
            .any(|word| ["on", "from", "in", "by", "within", "to", "for"].contains(&word.as_str()));
        return is_a_place.then_some((side, SETS.contains(&used.as_str())));
    }
    None
}

/// How [`words`] writes the class `Script`.
const SCRIPT: &str = "class.script";

fn side_of(word: &str) -> Option<Side> {
    match word {
        "client"
        | "client-side"
        | "client-sided"
        | "localscript"
        | "localscripts"
        | "class.localscript"
        | "enum.runcontext.client" => Some(Side::Client),
        "server" | "servers" | "server-side" | "enum.runcontext.server" => Some(Side::Server),
        _ => None,
    }
}

/// The words of a sentence in lower case, without marks. A comma counts as a word, and a link to
/// something in the reference is what it leads to.
fn words(sentence: &str) -> Vec<String> {
    let mut found = Vec::new();
    for word in sentence.split_whitespace() {
        let ends = word.ends_with([',', ';', ':']);
        let word = word.split("](").next().unwrap_or(word);
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let word = word.split('|').next().unwrap_or(word);
        if !word.is_empty() {
            let plain = word.replace('\u{2011}', "-").replace('\u{2019}', "'");
            found.push(plain.to_lowercase());
            if ends {
                found.push(",".into());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// None of these sentences is Roblox's. The ways they are written are.
    #[test]
    fn a_sentence_that_limits_a_use_to_one_side_is_found() {
        let client = Some((Side::Client, false));
        let server = Some((Side::Server, false));
        for (sentence, expected) in [
            (
                "The kettle can only be boiled, or used, on the client.",
                client,
            ),
            ("Can only be called from the **server**.", server),
            ("Kettles must be called within server scripts.", server),
            (
                "You can only use it in a `Class.LocalScript`, by hand.",
                client,
            ),
            ("It will only work when used in a `Class.Script`.", server),
            ("It will only work if called from a `Class.Script`.", server),
            (
                "Note that kettles are only available in a `Class.Script` whose context is \
                 `Enum.RunContext.Client|Client`.",
                client,
            ),
            ("This is a server-only call that waits.", server),
            ("This event is client-side only, and rarely fires.", client),
            ("Steam rises on the client only.", client),
            (
                "It can't be used in client scripts, whatever the kettle.",
                server,
            ),
            (
                "This property must be set on the server.",
                Some((Side::Server, true)),
            ),
            (
                "It cannot be set using a `Class.LocalScript` (sorry).",
                Some((Side::Server, true)),
            ),
            // These say what happens there, or speak of something else.
            ("On the server, it only works by day.", None),
            (
                "When called from the client, only one kettle is used.",
                None,
            ),
            ("The steam is only visible to the local client.", None),
            ("It only works if the server has water.", None),
            ("It throws only when called from the client.", None),
            ("It must not be called from the client.", server),
            (
                "It cannot be called on the client for a kettle that is empty.",
                None,
            ),
            (
                "It cannot be set by a `Class.Script` or `Class.LocalScript`.",
                None,
            ),
            ("This lid can only be used on the server.", None),
            ("It is not used by the server.", None),
            ("Only.", None),
            ("", None),
        ] {
            assert_eq!(side_in(sentence, None), expected, "{sentence}");
        }
    }

    #[test]
    fn a_classs_text_counts_only_where_it_is_about_the_class() {
        for (sentence, is_found) in [
            ("The `Class.Kettle` can only be used on the server.", true),
            (
                "What is in Kettle can only be accessed by the server.",
                true,
            ),
            ("This service can only be used on the server.", true),
            ("Lids can only be used on the server.", false),
        ] {
            let found = side_in(sentence, Some("Kettle"));
            assert_eq!(found.is_some(), is_found, "{sentence}");
        }
    }

    #[test]
    fn sentences_are_taken_out_of_markdown() {
        let text = "One goes\non. Two!\n\nThree has no end\n\n- Four\n* Five `a.b` c\n\
                    ```lua\nprint(1) -- Never.\n```\nSix <td>seven</td> eight.\nnine";
        assert_eq!(
            sentences(text),
            [
                "One goes on.",
                "Two!",
                "Three has no end",
                "Four",
                "Five `a.b` c",
                "Six",
                "td",
                "seven",
                "/td",
                "eight.",
                "nine",
            ]
        );
    }
}
