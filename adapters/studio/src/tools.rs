//! The tools of Studio's MCP server the adapter may call (decision 0001 rule 2, 0007 rule 4).
//!
//! [`StudioTool`] is a closed type: the only function that sends `tools/call`
//! ([`crate::connection::Connection::call`]) takes one, so no other tool name can be sent. Every
//! other tool the server lists, `save_place`, `upload_image` and the `generate_*` family
//! included, can't be named in adapter code.

use std::fmt;

/// One allowlisted tool of Studio's MCP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StudioTool {
    /// `list_roblox_studios`: the open Studio instances and their `studio_id`s.
    ListRobloxStudios,
    /// `get_studio_state`: a Studio's mode and data models, as text (`studio.capture`).
    GetStudioState,
    /// `search_game_tree`: the instance tree under a path.
    SearchGameTree,
    /// `inspect_instance`: one instance's properties, children and `uniqueId`.
    InspectInstance,
    /// `execute_luau`: runs Luau in a data model; the only write route (0007 rule 10).
    ExecuteLuau,
    /// `script_read`: a script's source (for 1.6).
    ScriptRead,
    /// `start_stop_play`: starts or stops a playtest (`studio.run_tests`, decision 0013; 3.5).
    StartStopPlay,
    /// `get_console_output`: the output log (for 3.5).
    GetConsoleOutput,
    /// `screen_capture`: a picture of the 3D view (`studio.capture`).
    ScreenCapture,
}

impl StudioTool {
    /// Every allowlisted tool, in the order of decision 0001 rule 2.
    pub const ALL: [StudioTool; 9] = [
        StudioTool::ListRobloxStudios,
        StudioTool::GetStudioState,
        StudioTool::SearchGameTree,
        StudioTool::InspectInstance,
        StudioTool::ExecuteLuau,
        StudioTool::ScriptRead,
        StudioTool::StartStopPlay,
        StudioTool::GetConsoleOutput,
        StudioTool::ScreenCapture,
    ];

    /// The tool's name on the server.
    pub fn name(self) -> &'static str {
        match self {
            StudioTool::ListRobloxStudios => "list_roblox_studios",
            StudioTool::GetStudioState => "get_studio_state",
            StudioTool::SearchGameTree => "search_game_tree",
            StudioTool::InspectInstance => "inspect_instance",
            StudioTool::ExecuteLuau => "execute_luau",
            StudioTool::ScriptRead => "script_read",
            StudioTool::StartStopPlay => "start_stop_play",
            StudioTool::GetConsoleOutput => "get_console_output",
            StudioTool::ScreenCapture => "screen_capture",
        }
    }

    /// The allowlisted tool with this server name, if there is one.
    pub fn from_name(name: &str) -> Option<StudioTool> {
        StudioTool::ALL.into_iter().find(|t| t.name() == name)
    }
}

impl fmt::Display for StudioTool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Tools decision 0001 rule 2 keeps unreachable until a roadmap item adds them with separate
/// approval (§13.6). Listed so tests can prove none is allowlisted; `generate_` is a prefix.
pub const EXCLUDED: [&str; 8] = [
    "save_place",
    "open_place",
    "close_place",
    "insert_asset",
    "upload_image",
    "open_cloud_invoke",
    "generate_",
    "submit_feedback",
];

/// Whether `name` is one of the excluded tools (or a `generate_*` tool).
pub fn is_excluded(name: &str) -> bool {
    EXCLUDED
        .iter()
        .any(|x| name == *x || (x.ends_with('_') && name.starts_with(x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_names_no_excluded_tool() {
        for tool in StudioTool::ALL {
            assert!(!is_excluded(tool.name()), "{tool} is excluded");
        }
        let names: Vec<_> = StudioTool::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(
            names,
            [
                "list_roblox_studios",
                "get_studio_state",
                "search_game_tree",
                "inspect_instance",
                "execute_luau",
                "script_read",
                "start_stop_play",
                "get_console_output",
                "screen_capture",
            ]
        );
    }

    #[test]
    fn excluded_tools_have_no_variant() {
        for name in [
            "save_place",
            "open_place",
            "close_place",
            "insert_asset",
            "upload_image",
            "open_cloud_invoke",
            "generate_mesh",
            "generate_avatar",
            "submit_feedback",
            "store_image",
            "multi_edit",
        ] {
            assert_eq!(
                StudioTool::from_name(name),
                None,
                "{name} must not be allowlisted"
            );
        }
        assert!(is_excluded("generate_scene"));
        assert!(!is_excluded("execute_luau"));
    }

    #[test]
    fn names_round_trip() {
        for tool in StudioTool::ALL {
            assert_eq!(StudioTool::from_name(tool.name()), Some(tool));
        }
    }
}
