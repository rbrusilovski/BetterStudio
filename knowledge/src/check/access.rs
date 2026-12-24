//! Who may use what the reference has, and where.
//!
//! Security, capabilities, `ReadOnly` and `NotScriptable` are facts in the reference, so going
//! against one is a mistake. That something only works on the client or on the server stands nowhere
//! but in Roblox's sentences. Those are looked for by their words, and what is found is `unsure`,
//! with the sentence: whoever asks can read it.

use super::judge::{engine_data, has_tag};
use super::{KnownKind, Reason, ScriptKind};
use crate::error::Result;
use crate::lookup::names::{At, Names, is_plain_word};
use crate::store::{Snapshot, unreadable};

/// What stands against a use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Against {
    pub reason: Reason,
    /// Roblox's own word for it in the reference, or its sentence.
    pub mark: String,
    /// Where it works, by that sentence.
    pub works_on: Option<Side>,
    /// Whether it is only read, and nothing says that a script it is closed to fails then.
    pub may_be_read: bool,
}

/// Which side of a running game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Client,
    Server,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Client => Self::Server,
            Self::Server => Self::Client,
        }
    }
}

/// What stands against using `at` in a script of this kind, or against setting it.
pub(super) fn against(
    snapshot: &Snapshot,
    names: &Names,
    at: At,
    sets: bool,
    kind: KnownKind,
) -> Result<Option<Against>> {
    let is = names.get(at).kind.as_str();
    let found = |reason, mark: &str| {
        Ok(Some(Against {
            reason,
            mark: mark.into(),
            works_on: None,
            may_be_read: false,
        }))
    };
    let owner = names.get(at).owner;
    // Code for where a library lacks something sets it, and then that never runs here.
    if sets
        && (names.get(owner).kind == "library"
            || ["constructor", "function", "constant"].contains(&is))
    {
        return found(Reason::MaybeReadOnly, OF_A_LIBRARY);
    }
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
    let is_the_games = kind.is_the_games();
    let is_a_plugins = kind.known() == Some(ScriptKind::Plugin);
    match level_here {
        OPEN => {}
        "PluginSecurity" if is_a_plugins => {}
        "PluginSecurity" if is_the_games => return found(Reason::PluginOnly, level_here),
        "PluginSecurity" => return found(Reason::MaybeNotAllowed, level_here),
        "RobloxScriptSecurity" | "RobloxEngineSecurity" | "NotAccessibleSecurity" => {
            let reason = match sets && level("read") == OPEN {
                true => Reason::ReadOnly,
                false => Reason::NotForScripts,
            };
            return found(reason, level_here);
        }
        _ => {
            // The reference has no word that a plugin has it, so a file's name is enough here.
            let reason = match runs_on(kind) {
                Some(_) => Reason::NotForScripts,
                None => Reason::MaybeNotAllowed,
            };
            let level = Some(level_here).filter(|level| is_plain_word(level));
            return found(reason, level.unwrap_or(ODD_LEVEL));
        }
    }
    match closing_capability(snapshot, names, at, sets)? {
        None => {}
        Some(PLUGIN_CAPABILITY) if is_a_plugins => {}
        Some(PLUGIN_CAPABILITY) => {
            let fails = sets || is == "method" || reading_fails(&text_of(snapshot, names, at)?);
            return Ok(Some(Against {
                reason: match is_the_games && fails {
                    true => Reason::PluginOnly,
                    false => Reason::MaybeNotAllowed,
                },
                mark: PLUGIN_CAPABILITY.into(),
                works_on: None,
                may_be_read: !fails,
            }));
        }
        Some(needed) => return found(Reason::MaybeNotAllowed, needed),
    }
    if tagged(NOT_SCRIPTABLE)? {
        return found(Reason::NotForScripts, NOT_SCRIPTABLE);
    }
    if sets && names.get(owner).kind == "datatype" && !is_filled_by_setting(snapshot, names, owner)?
    {
        return found(Reason::MaybeReadOnly, "");
    }
    // What a plugin does at the side of a running game is another matter. An enum works everywhere: its
    // text is about what uses it.
    let has_sides = ["class", "property", "event", "method", "callback"].contains(&is);
    if is_a_plugins || !has_sides {
        return Ok(None);
    }
    let only = only_on(snapshot, names, at, sets)?;
    let wrong = only.filter(|(side, _)| runs_on(kind) != Some(*side));
    Ok(wrong.map(|(side, sentence)| Against {
        reason: Reason::MaybeWrongSide,
        mark: sentence,
        works_on: Some(side),
        may_be_read: false,
    }))
}

/// The side that a script of this kind runs on, as far as that is known.
pub(super) fn runs_on(kind: KnownKind) -> Option<Side> {
    match kind.known()? {
        ScriptKind::Client => Some(Side::Client),
        ScriptKind::Server => Some(Side::Server),
        ScriptKind::Module | ScriptKind::Plugin => None,
    }
}

/// What everybody may use.
const OPEN: &str = "None";

/// The tag of a property that only the Properties window has.
pub(super) const NOT_SCRIPTABLE: &str = "NotScriptable";

/// In place of a level that isn't one plain word: it would stand in a sentence of ours.
pub(super) const ODD_LEVEL: &str = "odd level";

/// In place of a mark: what is part of a library, or of a datatype itself and not of its values.
pub(super) const OF_A_LIBRARY: &str = "library";

/// The capability that plugins have and a game's scripts can't get.
pub(super) const PLUGIN_CAPABILITY: &str = "PluginOrOpenCloud";

/// The others that Roblox's page on what scripts are capable of doesn't have, so nobody can say who
/// has them. **Every other capability is one that ordinary scripts have.**
const UNEXPLAINED_CAPABILITIES: [&str; 3] = ["Assistant", "InternalTest", "Unknown"];

/// The capability that keeps scripts of a game from using or setting `at`, if it needs one.
fn closing_capability(
    snapshot: &Snapshot,
    names: &Names,
    at: At,
    sets: bool,
) -> Result<Option<&'static str>> {
    let mut needed = None;
    if sets {
        needed = engine_data(snapshot, names, at, "writeCapabilities")?;
    }
    if needed.is_none() {
        needed = engine_data(snapshot, names, at, "capabilities")?;
    }
    let needed = needed.as_ref().and_then(serde_json::Value::as_array);
    let is_needed = |one: &&str| needed.is_some_and(|all| all.iter().any(|needs| needs == *one));
    let mut closing = std::iter::once(PLUGIN_CAPABILITY).chain(UNEXPLAINED_CAPABILITIES);
    Ok(closing.find(is_needed))
}

/// Whether Roblox's text about a property says that a script that only looks at it fails.
fn reading_fails(text: &str) -> bool {
    sentences(text).iter().any(|sentence| {
        let words = words(sentence);
        let has = |any: &[&str]| words.iter().any(|word| any.contains(&word.as_str()));
        has(&["access", "accessing", "read", "reading"])
            && has(&["error", "errors"])
            && has(&[SCRIPT, "class.localscript"])
    })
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
    let text = text_of(snapshot, names, at)?;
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

/// What Roblox says of `at`.
fn text_of(snapshot: &Snapshot, names: &Names, at: At) -> Result<String> {
    (snapshot.db())
        .query_row(
            "SELECT coalesce(summary, '') || '\n\n' || coalesce(description, '')
             FROM symbol WHERE id = ?1",
            [&names.get(at).id],
            |row| row.get(0),
        )
        .map_err(unreadable)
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
    if class.is_none()
        && let Some(found) = fails_on(words)
    {
        return Some(found);
    }
    // "On the server, it only …" says what happens there, not that it is the only place.
    if ["when", "if", "for", "on", "in", "while", "unless"].contains(&word(0)) {
        return None;
    }
    let subjects = [
        "method",
        "function",
        "event",
        "property",
        "service",
        "api",
        "object",
        "callback",
        "call",
        "is",
        "can",
        "must",
        "should",
        "may",
        "server-only",
        "client-only",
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
            // "only server scripts receive this event"
            "only"
                if ["script", "scripts"].contains(&word(at + 2))
                    && side_of(next).is_some()
                    && (at..words.len()).any(|at| word(at) == "this") =>
            {
                side_of(next).map(|side| (side, false))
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
                is_all.then_some((side.other(), SETS.contains(&word(use_at))))
            }
            _ => None,
        }
    })
}

/// The side something works on, by a sentence that it fails on the other: "called from a client, it
/// will throw an error".
fn fails_on(words: &[String]) -> Option<(Side, bool)> {
    let fails = ["throw", "throws", "error", "errors", "fail", "fails"];
    (0..words.len()).find_map(|at| {
        let sets = ["assigning", "assigned", "setting", "set"].contains(&&*words[at]);
        if !sets && !["called", "calling", "used", "using"].contains(&&*words[at]) {
            return None;
        }
        let mut after = words[at + 1..].iter().map(String::as_str);
        let mut next = after.next()?;
        for skipped in [&["it", "this"][..], &["from", "on"], &["a", "the"]] {
            if skipped.contains(&next) {
                next = after.next()?;
            } else if skipped.contains(&"on") {
                return None;
            }
        }
        let other = side_of(next)?.other();
        // "a client that has left" is only about those.
        let mut rest = after.take(MOST_TO_FAILS).take_while(|word| *word != "that");
        rest.any(|word| fails.contains(&word))
            .then_some((other, sets))
    })
}

/// How far from the side it can stand that something fails there, in words.
const MOST_TO_FAILS: usize = 6;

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
            ("This client-only event tells of steam.", client),
            ("Note that only server scripts hear this event.", server),
            (
                "If there is no kettle or if this is called from a client, it will throw an error.",
                server,
            ),
            ("If used on the server it fails.", client),
            (
                "Setting it from a client throws an error.",
                Some((Side::Server, true)),
            ),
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
            ("Only server scripts hear steam.", None),
            (
                "Calling it from a client that has left throws an error.",
                None,
            ),
            (
                "When called from a client, it boils water. It never fails.",
                None,
            ),
            ("Only.", None),
            ("", None),
        ] {
            assert_eq!(side_in(sentence, None), expected, "{sentence}");
        }
    }

    #[test]
    fn a_text_can_say_that_looking_at_a_property_fails() {
        for (text, expected) in [
            (
                "It boils. Reading this from a `Class.Script` gives an error.",
                true,
            ),
            (
                "Reading this is fine. A `Class.Script` can have an error.",
                false,
            ),
            ("How to read an error.", false),
            ("", false),
        ] {
            assert_eq!(reading_fails(text), expected, "{text}");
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
