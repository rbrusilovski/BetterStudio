//! Which side of Roblox something is about: the client or the server, editing or playing, a
//! plugin or a game (check 8). A thing that holds on one side is often wrong on the other.

use schemars::JsonSchema;
use serde::Serialize;

/// One side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// A player's own computer.
    Client,
    /// Roblox's computer that runs the game.
    Server,
    /// A place open in Studio, not running.
    Editing,
    /// A playtest or a running game.
    Playing,
    /// A Studio plugin.
    Plugin,
    /// A published game.
    Game,
}

impl Side {
    pub(super) fn in_words(self) -> &'static str {
        match self {
            Side::Client => "the client",
            Side::Server => "the server",
            Side::Editing => "editing in Studio",
            Side::Playing => "a running game",
            Side::Plugin => "plugins",
            Side::Game => "games",
        }
    }
}

const PAIRS: [(Side, Side); 3] = [
    (Side::Client, Side::Server),
    (Side::Editing, Side::Playing),
    (Side::Plugin, Side::Game),
];

/// The words that name each side, small and with single spaces.
const NAMED_BY: [(Side, &[&str]); 6] = [
    (
        Side::Client,
        &[
            "client",
            "clients",
            "localscript",
            "localscripts",
            "local script",
            "local scripts",
        ],
    ),
    (
        Side::Server,
        &["server", "servers", "serverscriptservice", "serverstorage"],
    ),
    (
        Side::Editing,
        &[
            "edit mode",
            "edit time",
            "in edit",
            "while editing",
            "when editing",
        ],
    ),
    (
        Side::Playing,
        &[
            "playtest",
            "playtests",
            "playtesting",
            "play test",
            "play mode",
            "run mode",
            "at runtime",
            "while playing",
            "running game",
            "game is running",
            "game runs",
        ],
    ),
    (
        Side::Plugin,
        &[
            "plugin",
            "plugins",
            "plugingui",
            "dockwidgetplugingui",
            "pluginmouse",
        ],
    ),
    (
        Side::Game,
        &[
            "published game",
            "published games",
            "published experience",
            "live game",
            "live games",
            "live experience",
        ],
    ),
];

/// How a question names a game as its side. A page says `in a game` of anything.
const IN_A_GAME: [&str; 2] = ["in", "inside"];
const WHOSE_GAME: [&str; 8] = ["a", "an", "any", "my", "our", "the", "this", "your"];
const A_GAME: [&str; 4] = ["game", "games", "experience", "experiences"];

/// What rules out the side after it: `not in a plugin`. These little words can stand between.
const RULES_OUT: [&str; 7] = [
    "not", "never", "except", "without", "outside", "instead", "rather",
];
const BETWEEN: [&str; 26] = [
    "a", "an", "any", "as", "at", "by", "for", "from", "in", "inside", "into", "my", "of", "on",
    "our", "own", "running", "some", "studio", "than", "the", "this", "through", "using", "with",
    "your",
];
/// `It works in Studio, but not in my game` is about both sides, as is a question that asks why.
const BOTH: [&str; 3] = ["and", "but", "or"];
const WHY: &str = "why";

/// The words of `text`, small and without signs. An MCP server and its clients are programs beside
/// Studio, not sides of a game.
fn words_of(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    let mut all: Vec<String> = Vec::new();
    for word in words.map(str::to_lowercase) {
        let of_mcp = all.last().is_some_and(|before| before == "mcp");
        if !(of_mcp && ["server", "client"].contains(&&*word)) {
            all.push(word);
        }
    }
    all
}

/// The sides that a question is about. One that it rules out means the opposite one.
pub(super) fn asked_about(question: &str) -> Vec<Side> {
    let all = words_of(question);
    let is = |at: Option<usize>, list: &[&str]| at.is_some_and(|at| list.contains(&&*all[at]));
    let before = |at: usize| at.checked_sub(1);
    let (mut wanted, mut ruled_out) = (Vec::new(), Vec::new());
    let mut name = |side: Side, from: usize| {
        let mut at = before(from);
        while is(at, &BETWEEN) {
            at = at.and_then(before);
        }
        if !is(at, &RULES_OUT) {
            wanted.push(side);
        } else if !is(at.and_then(before), &BOTH) && !all.iter().any(|word| word == WHY) {
            ruled_out.push(side);
        }
    };
    for from in 0..all.len() {
        for (side, names) in &NAMED_BY {
            for of_name in names.iter().map(|name| name.split(' ')) {
                let here = all[from..].iter().map(String::as_str);
                if here.take(of_name.clone().count()).eq(of_name) {
                    name(*side, from);
                }
            }
        }
        if let [first, whose, game, ..] = &all[from..]
            && IN_A_GAME.contains(&&**first)
            && WHOSE_GAME.contains(&&**whose)
            && A_GAME.contains(&&**game)
        {
            name(Side::Game, from);
        }
    }
    for (a, b) in PAIRS {
        for (side, opposite) in [(a, b), (b, a)] {
            if ruled_out.contains(&side) && !wanted.contains(&side) {
                wanted.push(opposite);
            }
        }
    }
    wanted.sort_by_key(|side| NAMED_BY.iter().position(|(named, _)| named == side));
    wanted.dedup();
    wanted
}

/// The sides that a passage is about, which can be fewer than it names.
pub(super) fn about(title: &str, text: &str) -> Vec<Side> {
    let mut sides = named(&format!("{title}\n{text}"));
    if !named(title).contains(&Side::Plugin) && !is_about_plugins(text) {
        sides.retain(|side| *side != Side::Plugin);
    }
    sides
}

/// Much that works in games says something of plugins too. It is about them when much of it is, or
/// when it says that `only plugins` can use it.
fn is_about_plugins(text: &str) -> bool {
    let of_plugins = |text: &str| named(text).contains(&Side::Plugin);
    let sentences = text.split(". ").filter(|sentence| of_plugins(sentence));
    let only = |sentence: &str| words_of(sentence).iter().any(|word| word == "only");
    let times = sentences.clone().count();
    text.len() < times * ONE_IN || sentences.clone().any(only)
}

/// How many bytes there are at most for each sentence about plugins.
const ONE_IN: usize = 300;

/// The sides that `text` names.
pub(super) fn named(text: &str) -> Vec<Side> {
    let words = format!(" {} ", words_of(text).join(" "));
    let named = |names: &[&str]| {
        names
            .iter()
            .any(|name| words.contains(&format!(" {name} ")))
    };
    let sides = NAMED_BY.iter().filter(|(_, names)| named(names));
    sides.map(|(side, _)| *side).collect()
}

/// The side a question is about and the opposite one, when `about` only names that.
pub(super) fn other(question: &[Side], about: &[Side]) -> Option<(Side, Side)> {
    let only =
        |sides: &[Side], one: &Side, other: &Side| sides.contains(one) && !sides.contains(other);
    PAIRS.iter().find_map(|(a, b)| {
        if only(question, a, b) && only(about, b, a) {
            Some((*a, *b))
        } else if only(question, b, a) && only(about, a, b) {
            Some((*b, *a))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_names_a_side_only_by_whole_words() {
        assert_eq!(named("Runs in a LocalScript."), [Side::Client]);
        assert_eq!(
            named("From client to server-side code"),
            [Side::Client, Side::Server]
        );
        assert_eq!(
            named("While editing, a plugin can"),
            [Side::Editing, Side::Plugin]
        );
        assert_eq!(named("Shows a PluginGui"), [Side::Plugin]);
        assert!(named("Studio's MCP server observes credits").is_empty());
    }

    #[test]
    fn a_question_says_its_side_in_more_ways() {
        for (question, sides) in [
            ("How do I undo a change in my game?", vec![Side::Game]),
            ("Can a button in the experience do it?", vec![Side::Game]),
            (
                "How do I get the mouse in a game, not in a plugin?",
                vec![Side::Game],
            ),
            (
                "Does it run on the client, not the server?",
                vec![Side::Client],
            ),
            (
                "Does a plugin of mine run in my game?",
                vec![Side::Plugin, Side::Game],
            ),
            ("Why does my plugin not open?", vec![Side::Plugin]),
            ("How do I make a game about plants?", vec![]),
        ] {
            assert_eq!(asked_about(question), sides, "{question}");
        }
        // A page that says so can still be about plugins alone.
        assert_eq!(named("A plugin in a game's place"), [Side::Plugin]);
    }

    #[test]
    fn whose_game_it_is_makes_no_difference() {
        for whose in ["a", "an", "any", "my", "our", "the", "this", "your"] {
            let question = format!("Can I polish it in {whose} game?");
            assert_eq!(asked_about(&question), [Side::Game], "{question}");
        }
    }

    /// Whoever rules a side out asks about the opposite one.
    #[test]
    fn a_side_that_is_ruled_out_is_not_the_one_asked_about() {
        let (client, server) = (vec![Side::Client], vec![Side::Server]);
        let (plugin, game) = (vec![Side::Plugin], vec![Side::Game]);
        let editing = vec![Side::Editing];
        for (question, sides) in [
            ("How do I add a button in Studio, not in my game?", &plugin),
            ("How do I add a button, but not in a game?", &vec![]),
            ("How do I read the mouse, not in a plugin?", &game),
            ("How do I read the mouse, not from any plugin?", &game),
            ("How do I read the mouse, not with a Studio plugin?", &game),
            ("How do I read the mouse without a plugin?", &game),
            ("How do I read the mouse without using some plugin?", &game),
            ("How do I read the mouse outside of a plugin?", &game),
            ("How do I read the mouse instead of by plugin?", &game),
            (
                "How do I read the mouse rather than through a plugin?",
                &game,
            ),
            ("How do I save it, not in a local script?", &server),
            ("How do I save it, not on the client?", &server),
            ("How do I save it, not for this client?", &server),
            ("How do I save it, never on the client?", &server),
            ("How do I save it anywhere except on the client?", &server),
            ("How do I save it, not on the server?", &client),
            ("How do I save it without my own server?", &client),
            ("How do I move it, not at runtime?", &editing),
            ("How do I move it, not in a running game?", &editing),
            // Both sides, as they are compared.
            ("Why does it work in a plugin, not in my game?", &plugin),
            ("It opens in a plugin and not in my game?", &plugin),
            ("It opens in a plugin or not in my game?", &plugin),
            ("Why is it not in a plugin?", &vec![]),
            ("It saves and not on the server?", &vec![]),
            ("Must I save it or not on the server?", &vec![]),
            ("Can the client do it, not on the client?", &client),
            // Something else is ruled out.
            ("Why can't my plugin not save?", &plugin),
            ("How do I not lag the server?", &server),
        ] {
            assert_eq!(&asked_about(question), sides, "{question}");
        }
    }

    #[test]
    fn a_text_is_about_plugins_when_much_of_it_is() {
        let long = "It polishes, and polishes. ".repeat(20);
        let plugins = |title: &str, text: &str| about(title, text).contains(&Side::Plugin);
        assert!(plugins("Care", "A plugin can polish."));
        assert!(plugins("Plugins", &long));
        assert!(plugins("Care", &format!("{long}Only a plugin can.")));
        assert!(plugins("Care", &format!("{long}A plugin can. Plugins do.")));
        assert!(!plugins("Care", &format!("{long}A plugin can.")));
        let server = format!("{long}The server can.");
        assert_eq!(about("Care", &server), [Side::Server]);
    }

    #[test]
    fn only_the_opposite_side_alone_is_the_other_side() {
        let (client, server) = (Side::Client, Side::Server);
        assert_eq!(other(&[client], &[server]), Some((client, server)));
        assert_eq!(other(&[server], &[client]), Some((server, client)));
        assert_eq!(other(&[client], &[client, server]), None);
        assert_eq!(other(&[client, server], &[server]), None);
        assert_eq!(other(&[], &[server]), None);
        assert_eq!(other(&[client], &[Side::Playing]), None);
    }
}
