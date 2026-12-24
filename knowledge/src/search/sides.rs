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

/// These little words can stand between `not` or `without` and the side that it rules out.
const BETWEEN: [&str; 13] = [
    "a", "any", "at", "by", "for", "from", "in", "inside", "my", "on", "the", "this", "your",
];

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

/// The sides that a question is about. One that its end plainly rules out means the opposite one.
pub(super) fn asked_about(question: &str) -> Vec<Side> {
    let words = words_of(question);
    // Why something works on one side and not on the other is about both.
    let ruled_out = ruled_out(question).filter(|_| !words.iter().any(|word| word == "why"));
    match ruled_out {
        Some((side, last_words)) => {
            let mut wanted = asked_in(&words[..words.len() - last_words]);
            let pair = PAIRS.iter().find(|(a, b)| [*a, *b].contains(&side));
            let opposite = pair.map(|(a, b)| if *a == side { *b } else { *a });
            if !wanted.contains(&side) {
                wanted.extend(opposite.filter(|side| !wanted.contains(side)));
            }
            wanted
        }
        None => asked_in(&words),
    }
}

/// The side that a question rules out with its last words, and how many those are: `without a
/// plugin?`, or `, not in a plugin?` with a sign before it. Nothing is ruled out in `without a
/// server restart?` or `when a player is not in the server?`.
fn ruled_out(question: &str) -> Option<(Side, usize)> {
    let question = question.trim_end_matches(|c: char| !c.is_alphanumeric());
    let after_a_sign = question.rfind([',', ';', ':', '(', '\u{2013}', '\u{2014}']);
    let part = words_of(&question[after_a_sign.unwrap_or(0)..]);
    let at = if part.first().is_some_and(|word| word == "not") {
        0
    } else {
        part.iter().rposition(|word| word == "without")?
    };
    let rest = &part[at + 1..];
    // A name can begin with one of the little words itself: `at runtime`, `in my game`.
    let little = rest.iter().take_while(|word| BETWEEN.contains(&&***word));
    (0..=little.count()).find_map(|from| {
        let name = &rest[from..];
        let side = asked_in(name)
            .into_iter()
            .find(|side| names_only(name, *side))?;
        Some((side, part.len() - at))
    })
}

/// The sides that these words of a question name. `Not in my game` without a clear meaning says
/// nothing of games.
fn asked_in(words: &[String]) -> Vec<Side> {
    let mut sides = named_in(words);
    let mut games = (0..words.len()).filter(|at| is_in_a_game(&words[*at..]));
    let names_a_game = games.any(|at| at == 0 || words[at - 1] != "not");
    if names_a_game && !sides.contains(&Side::Game) {
        sides.push(Side::Game);
    }
    sides
}

/// Whether `words` are a name of `side` and nothing else.
fn names_only(words: &[String], side: Side) -> bool {
    let whole = words.join(" ");
    let mut names = NAMED_BY.iter().filter(|(named, _)| *named == side);
    names.any(|(_, names)| names.contains(&&*whole))
        || (side == Side::Game && words.len() == 3 && is_in_a_game(words))
}

/// Whether `words` begin with `in my game` or its like.
fn is_in_a_game(words: &[String]) -> bool {
    matches!(words, [first, whose, game, ..]
        if IN_A_GAME.contains(&&**first)
            && WHOSE_GAME.contains(&&**whose)
            && A_GAME.contains(&&**game))
}

/// The sides that a passage is about, for this question. Those are the ones it names. But "in my
/// game" is said of nearly anything, and much that works in games says something of plugins too. So
/// for such a question, a passage is only about plugins when its title or a sentence says so.
pub(super) fn about(question: &str, title: &str, text: &str) -> Vec<Side> {
    let mut sides = named(&format!("{title}\n{text}"));
    let paragraphs = text.split("\n\n");
    let mut sentences = paragraphs.flat_map(|paragraph| paragraph.split(". "));
    if !named(question).contains(&Side::Game)
        && sides.contains(&Side::Plugin)
        && !named(title).contains(&Side::Plugin)
        && !sentences.any(is_for_plugins_only)
    {
        sides.retain(|side| *side != Side::Plugin);
    }
    sides
}

/// Whether a sentence says that only plugins can do something: `can only be used by plugins`, `only
/// be called from Studio plugins`. An `only` about something else says nothing of them.
fn is_for_plugins_only(sentence: &str) -> bool {
    let words = words_of(sentence);
    let limits = |rest: &[String]| {
        let by = rest.iter().take(4).position(|word| BY.contains(&&**word));
        let after = by.map_or(&[][..], |by| &rest[by + 1..]);
        let mut after = after
            .iter()
            .skip_while(|word| WHAT_PLUGINS.contains(&&***word));
        after
            .next()
            .is_some_and(|word| ["plugin", "plugins"].contains(&&**word))
    };
    let mut only = words.iter().enumerate().filter(|(_, word)| *word == "only");
    only.any(|(at, _)| limits(&words[at + 1..]))
}

const BY: [&str; 4] = ["by", "from", "in", "to"];
/// `Class` is how Roblox's pages write a link: `Class.Plugin`.
const WHAT_PLUGINS: [&str; 4] = ["a", "any", "class", "studio"];

/// The sides that `text` names.
pub(super) fn named(text: &str) -> Vec<Side> {
    named_in(&words_of(text))
}

fn named_in(words: &[String]) -> Vec<Side> {
    let words = format!(" {} ", words.join(" "));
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
        for place in [
            "inside my game",
            "in my games",
            "in my experience",
            "in my experiences",
        ] {
            let question = format!("Can I polish it {place}?");
            assert_eq!(asked_about(&question), [Side::Game], "{question}");
        }
    }

    /// Whoever plainly rules a side out asks about the opposite one.
    #[test]
    fn a_side_that_is_ruled_out_is_not_the_one_asked_about() {
        let (client, server) = (vec![Side::Client], vec![Side::Server]);
        let (plugin, game) = (vec![Side::Plugin], vec![Side::Game]);
        let editing = vec![Side::Editing];
        for (question, sides) in [
            ("How do I add a button in Studio, not in my game?", &plugin),
            ("How do I add a button, not in the game", &plugin),
            ("How do I read the mouse, not in a plugin?", &game),
            ("How do I read the mouse \u{2014} not in a plugin?", &game),
            ("How do I read the mouse (not in a plugin)?", &game),
            ("How do I read the mouse \u{2013} not in a plugin?", &game),
            ("How do I read the mouse; not in a plugin?", &game),
            ("How do I read the mouse: not in a plugin?", &game),
            ("(How do I read the mouse, not in a plugin?)", &game),
            (
                "\u{201c}How do I read the mouse, not in a plugin?\u{201d},",
                &game,
            ),
            ("How do I read the mouse, not from any plugin?", &game),
            ("How do I read the mouse, not by a plugin?", &game),
            ("How do I read the mouse, not for plugins?", &game),
            ("How do I read the mouse, not inside my plugin?", &game),
            ("How do I read the mouse, not in your plugin?", &game),
            ("How do I read the mouse without a plugin?", &game),
            ("How do I read the mouse without this plugin?", &game),
            ("How do I save it, not in a local script?", &server),
            ("How do I save it, not on the client?", &server),
            ("How do I save it, not on an ordinary client?", &client),
            ("How do I save it, not on the server?", &client),
            ("Can the client do it, not the server?", &client),
            ("Can the client do it, not on the client?", &client),
            ("How do I move it, not at runtime?", &editing),
            ("How do I move it, not at a playtest?", &editing),
            // Both sides, as they are compared.
            ("Why does it work in a plugin, not in my game?", &plugin),
            (
                "Why does it run on the client, not on the server?",
                &vec![Side::Client, Side::Server],
            ),
        ] {
            assert_eq!(&asked_about(question), sides, "{question}");
        }
    }

    /// Where something else is ruled out, or nobody can tell, a side is only named.
    #[test]
    fn a_side_near_a_not_is_not_always_ruled_out() {
        let (client, server) = (vec![Side::Client], vec![Side::Server]);
        for (question, sides) in [
            ("How do I update my game without a server restart?", &server),
            ("How do I ban all except the server owner?", &server),
            ("How do I call it from outside the server?", &server),
            ("What if a player is not in the server anymore?", &server),
            ("What happens when a player is not in the server?", &server),
            (
                "If they left, not in the server anymore, what then?",
                &server,
            ),
            ("How do I not lag the server?", &server),
            ("How do I do it without lag on the client?", &client),
            ("It never runs on the client, how do I fix it?", &client),
            ("It works in Studio, but not in my game?", &vec![]),
            ("Why not in my game?", &vec![]),
            ("How do I test it, not in my game settings?", &vec![]),
            ("Is it in my game, a published game?", &vec![Side::Game]),
        ] {
            assert_eq!(&asked_about(question), sides, "{question}");
        }
    }

    #[test]
    fn a_text_is_about_plugins_when_it_says_that_only_they_can() {
        let about_them = |title: &str, text: &str| {
            about("Is it for my game?", title, text).contains(&Side::Plugin)
        };
        assert!(about_them("Plugins", "It polishes."));
        for text in [
            "It is slow. This can only be used by plugins or the command bar.",
            "Usable only from Studio plugins.",
            "Can only be called in `Class.Plugin|Plugins`",
            "It can only be done from any plugin.",
            "It is only open to a plugin.",
            "This can only be used safely by plugins.",
        ] {
            assert!(about_them("Care", text), "{text}");
        }
        for text in [
            "A plugin can polish.",
            "It only polishes when no tool or plugin is in use.",
            "It only works in Studio. Plugins can call it twice.",
            "# Only in Studio\n\nPlugins can call it twice.",
            "It only works in a game, a test or a plugin.",
            "Only polish it by hand, or use a plugin.",
            "It polishes for plugins, and only in the shed.",
            "It only polishes one spindle at a time when used by plugins.",
        ] {
            assert!(!about_them("Care", text), "{text}");
        }
        assert_eq!(about("Why?", "Care", "The server can."), [Side::Server]);
        let published = "Is it for a published game?";
        assert_eq!(about(published, "Care", "A plugin can."), [Side::Plugin]);
    }

    /// Fetching allows a page of nothing but tiny sentences. Reading it takes about twice as long as
    /// going through its words does, and not a dozen times.
    #[test]
    fn a_text_of_tiny_sentences_takes_no_longer_than_others() {
        let text = format!("A plugin can. {}", "x. ".repeat(100_000));
        let time = |read: &dyn Fn() -> Vec<Side>| {
            let start = std::time::Instant::now();
            assert!(read().len() < 2);
            start.elapsed()
        };
        // On a busy machine any one look can be slow, so one good pair in ten is enough.
        let mut tries = (0..10).map(|_| {
            let one_look = time(&|| named(&text));
            (
                one_look,
                time(&|| about("Is it for my game?", "Care", &text)),
            )
        });
        assert!(tries.any(|(one_look, whole)| whole < one_look * 4));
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
