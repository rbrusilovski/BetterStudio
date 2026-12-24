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
            Side::Game => "published games",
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
    (Side::Plugin, &["plugin", "plugins"]),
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

/// The sides that `text` names.
pub(super) fn named(text: &str) -> Vec<Side> {
    let mut words = String::from(" ");
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if !word.is_empty() {
            words.push_str(&word.to_lowercase());
            words.push(' ');
        }
    }
    // An MCP server and its clients are programs beside Studio, not sides of a game.
    let words = words
        .replace(" mcp server ", " mcp ")
        .replace(" mcp client ", " mcp ");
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
        assert!(named("Studio's MCP server observes credits").is_empty());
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
