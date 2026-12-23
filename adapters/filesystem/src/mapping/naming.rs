//! File naming per sync tool: which script a file name becomes (decision 0009 rule 4).

use std::fmt;

/// The sync tool a project uses, with the settings that change its naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// Rojo. `emit_legacy_scripts` is the project file's `emitLegacyScripts` (default `true`).
    Rojo {
        /// Whether `.client.luau` makes a `LocalScript` (true) or a client `Script` (false).
        emit_legacy_scripts: bool,
    },
    /// Roblox Studio's built-in Script Sync.
    ScriptSync,
}

/// A script's class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptClass {
    /// `Script`.
    Script,
    /// `LocalScript`.
    LocalScript,
    /// `ModuleScript`.
    ModuleScript,
}

impl ScriptClass {
    /// The class name as Studio spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptClass::Script => "Script",
            ScriptClass::LocalScript => "LocalScript",
            ScriptClass::ModuleScript => "ModuleScript",
        }
    }
}

impl fmt::Display for ScriptClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A `Script`'s `RunContext`, where the file name sets one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunContext {
    /// `Enum.RunContext.Server`.
    Server,
    /// `Enum.RunContext.Client`.
    Client,
    /// `Enum.RunContext.Legacy`.
    Legacy,
}

impl RunContext {
    /// The enum item's name, as Studio spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            RunContext::Server => "Server",
            RunContext::Client => "Client",
            RunContext::Legacy => "Legacy",
        }
    }
}

impl fmt::Display for RunContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What kind of script a file name makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScriptKind {
    /// The class.
    pub class: ScriptClass,
    /// The `RunContext`, where the tool's table gives one.
    pub run_context: Option<RunContext>,
}

impl ScriptKind {
    const fn new(class: ScriptClass, run_context: Option<RunContext>) -> Self {
        Self { class, run_context }
    }
}

/// What a file name is, for one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileName {
    /// A script named `name`.
    Script { name: String, kind: ScriptKind },
    /// An `init.*` script: its folder becomes this script.
    Init(ScriptKind),
    /// A script BetterStudio doesn't support (`.plugin.*`).
    UnsupportedScript,
    /// Not a script. `instance` is the name of the instance the tool makes from it, if any
    /// (Rojo turns models, text and JSON files into instances), for the duplicate-name check.
    NotAScript { instance: Option<String> },
}

/// Whether a file name ends in a Luau extension (`.luau` or `.lua`).
pub(crate) fn is_luau_file(file_name: &str) -> bool {
    strip_luau(file_name).is_some()
}

fn strip_luau(file_name: &str) -> Option<&str> {
    file_name
        .strip_suffix(".luau")
        .or_else(|| file_name.strip_suffix(".lua"))
}

/// Rojo's non-script file types that make an instance, longest suffix first (Rojo's
/// `default_sync_rules`). `.meta.json` makes none.
const ROJO_INSTANCE_SUFFIXES: &[&str] = &[
    ".project.jsonc",
    ".project.json",
    ".model.jsonc",
    ".model.json",
    ".jsonc",
    ".json",
    ".toml",
    ".csv",
    ".txt",
    ".rbxmx",
    ".rbxm",
    ".yaml",
    ".yml",
];

/// Classifies a file name (not a path) for a tool, as decision 0009 rule 4's tables say.
pub(crate) fn classify(file_name: &str, naming: Naming) -> FileName {
    let Some(stem) = strip_luau(file_name) else {
        let instance = match naming {
            Naming::Rojo { .. } if !is_meta_file(file_name) => ROJO_INSTANCE_SUFFIXES
                .iter()
                .find_map(|suffix| file_name.strip_suffix(suffix))
                .map(str::to_string),
            _ => None,
        };
        return FileName::NotAScript { instance };
    };
    let (name, kind) = match naming {
        Naming::ScriptSync => {
            if let Some(name) = stem.strip_suffix(".server") {
                (name, Some(script(RunContext::Server)))
            } else if let Some(name) = stem.strip_suffix(".client") {
                (name, Some(script(RunContext::Client)))
            } else if let Some(name) = stem.strip_suffix(".local") {
                (name, Some(ScriptKind::new(ScriptClass::LocalScript, None)))
            } else if let Some(name) = stem.strip_suffix(".legacy") {
                (name, Some(script(RunContext::Legacy)))
            } else if let Some(name) = stem.strip_suffix(".plugin") {
                (name, None)
            } else {
                (stem, Some(ScriptKind::new(ScriptClass::ModuleScript, None)))
            }
        }
        Naming::Rojo {
            emit_legacy_scripts,
        } => {
            if let Some(name) = stem.strip_suffix(".server") {
                let kind = if emit_legacy_scripts {
                    ScriptKind::new(ScriptClass::Script, None)
                } else {
                    script(RunContext::Server)
                };
                (name, Some(kind))
            } else if let Some(name) = stem.strip_suffix(".client") {
                let kind = if emit_legacy_scripts {
                    ScriptKind::new(ScriptClass::LocalScript, None)
                } else {
                    script(RunContext::Client)
                };
                (name, Some(kind))
            } else if let Some(name) = stem.strip_suffix(".plugin") {
                (name, None)
            } else {
                (stem, Some(ScriptKind::new(ScriptClass::ModuleScript, None)))
            }
        }
    };
    match kind {
        None => FileName::UnsupportedScript,
        Some(kind) if name == "init" => FileName::Init(kind),
        Some(kind) => FileName::Script {
            name: name.to_string(),
            kind,
        },
    }
}

fn script(run_context: RunContext) -> ScriptKind {
    ScriptKind::new(ScriptClass::Script, Some(run_context))
}

/// Whether a file is a Rojo meta file (`*.meta.json`), which BetterStudio doesn't apply.
pub(crate) fn is_meta_file(file_name: &str) -> bool {
    file_name.ends_with(".meta.json") || file_name.ends_with(".meta.jsonc")
}

/// Why an instance name can't be used, if it can't.
pub(crate) fn name_problem(name: &str, naming: Naming) -> Option<super::UnmappedReason> {
    use super::UnmappedReason;
    if name.is_empty() {
        return Some(UnmappedReason::InvalidName);
    }
    if name.contains('.') {
        return Some(UnmappedReason::NameHasDot);
    }
    if naming == Naming::ScriptSync && !script_sync_name_ok(name) {
        return Some(UnmappedReason::InvalidName);
    }
    None
}

/// Script Sync needs names that every file system it runs on accepts ("no duplicate names or
/// unsupported characters"); its page lists no characters, so this refuses what Windows does:
/// control characters, `<>:"/\|?*`, and a trailing space or dot.
fn script_sync_name_ok(name: &str) -> bool {
    !name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) && !name.ends_with(' ')
        && !name.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROJO: Naming = Naming::Rojo {
        emit_legacy_scripts: true,
    };
    const ROJO_MODERN: Naming = Naming::Rojo {
        emit_legacy_scripts: false,
    };

    fn named(name: &str, class: ScriptClass, run_context: Option<RunContext>) -> FileName {
        FileName::Script {
            name: name.to_string(),
            kind: ScriptKind { class, run_context },
        }
    }

    #[test]
    fn script_sync_table() {
        use RunContext::*;
        use ScriptClass::*;
        let cases = [
            ("Door.server.luau", named("Door", Script, Some(Server))),
            ("Door.client.luau", named("Door", Script, Some(Client))),
            ("Door.local.luau", named("Door", LocalScript, None)),
            ("Door.legacy.luau", named("Door", Script, Some(Legacy))),
            ("Door.luau", named("Door", ModuleScript, None)),
            ("Door.server.lua", named("Door", Script, Some(Server))),
            ("Door.lua", named("Door", ModuleScript, None)),
            ("Door.plugin.luau", FileName::UnsupportedScript),
            (
                "init.local.luau",
                FileName::Init(ScriptKind {
                    class: LocalScript,
                    run_context: None,
                }),
            ),
            (
                "init.luau",
                FileName::Init(ScriptKind {
                    class: ModuleScript,
                    run_context: None,
                }),
            ),
            ("Door.txt", FileName::NotAScript { instance: None }),
        ];
        for (file, want) in cases {
            assert_eq!(classify(file, Naming::ScriptSync), want, "{file}");
        }
    }

    #[test]
    fn rojo_table_with_legacy_scripts() {
        use ScriptClass::*;
        let cases = [
            ("Door.server.luau", named("Door", Script, None)),
            ("Door.client.luau", named("Door", LocalScript, None)),
            ("Door.luau", named("Door", ModuleScript, None)),
            ("Door.server.lua", named("Door", Script, None)),
            ("Door.lua", named("Door", ModuleScript, None)),
            // Rojo has no `.local` or `.legacy` suffix: a module named with a dot.
            ("Door.local.luau", named("Door.local", ModuleScript, None)),
            ("Door.plugin.luau", FileName::UnsupportedScript),
            (
                "init.client.luau",
                FileName::Init(ScriptKind {
                    class: LocalScript,
                    run_context: None,
                }),
            ),
            (
                "Door.model.json",
                FileName::NotAScript {
                    instance: Some("Door".to_string()),
                },
            ),
            ("Door.meta.json", FileName::NotAScript { instance: None }),
            ("README.md", FileName::NotAScript { instance: None }),
        ];
        for (file, want) in cases {
            assert_eq!(classify(file, ROJO), want, "{file}");
        }
    }

    #[test]
    fn rojo_table_without_legacy_scripts() {
        use RunContext::*;
        use ScriptClass::*;
        assert_eq!(
            classify("Door.server.luau", ROJO_MODERN),
            named("Door", Script, Some(Server))
        );
        assert_eq!(
            classify("Door.client.luau", ROJO_MODERN),
            named("Door", Script, Some(Client))
        );
        assert_eq!(
            classify("Door.luau", ROJO_MODERN),
            named("Door", ModuleScript, None)
        );
        assert_eq!(
            classify("init.server.luau", ROJO_MODERN),
            FileName::Init(ScriptKind {
                class: Script,
                run_context: Some(Server)
            })
        );
    }

    #[test]
    fn names_that_cant_be_used() {
        use super::super::UnmappedReason::*;
        assert_eq!(name_problem("Door", Naming::ScriptSync), None);
        assert_eq!(name_problem("Door.Frame", ROJO), Some(NameHasDot));
        assert_eq!(name_problem("", ROJO), Some(InvalidName));
        assert_eq!(name_problem("a:b", Naming::ScriptSync), Some(InvalidName));
        assert_eq!(name_problem("a?", Naming::ScriptSync), Some(InvalidName));
        assert_eq!(
            name_problem("trail ", Naming::ScriptSync),
            Some(InvalidName)
        );
        // Rojo itself accepts any name a file can have.
        assert_eq!(name_problem("a:b", ROJO), None);
    }
}
