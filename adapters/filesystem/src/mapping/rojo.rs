//! A Rojo project file's `tree` (decision 0009 rule 4; <https://rojo.space/docs/v7/project-format/>).

use std::fs;

use serde_json::{Map, Value};

use super::naming::{self, FileName, Naming};
use super::{
    Builder, FileMapping, MappedScript, Rule, SyncTool, UnmappedReason, WarningReason, dot_join,
};
use crate::roots::{self, Resolved, RootCheck};

impl Builder {
    /// Reads a Rojo project. `project` is the project file, resolved.
    pub(super) fn rojo(&mut self, roots: &dyn RootCheck, project: &Resolved, value: &Value) {
        self.tool = Some(SyncTool::Rojo);
        self.project_file = Some(project.relative.clone());
        let file = project.relative.clone();
        let fields = value.as_object();
        // `emitLegacyScripts` defaults to true.
        let emit_legacy_scripts = fields
            .and_then(|f| f.get("emitLegacyScripts"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let naming = Naming::Rojo {
            emit_legacy_scripts,
        };
        self.naming = Some(naming);
        if fields
            .and_then(|f| f.get("globIgnorePaths"))
            .and_then(Value::as_array)
            .is_some_and(|globs| !globs.is_empty())
        {
            self.warn(
                WarningReason::Ignored,
                Some(&file),
                "BetterStudio doesn't apply globIgnorePaths yet, so files it would ignore are still listed",
            );
        }
        let Some(tree) = fields
            .and_then(|f| f.get("tree"))
            .and_then(Value::as_object)
        else {
            self.warn(
                WarningReason::Malformed,
                Some(&file),
                "the project has no `tree` object, so nothing is mapped",
            );
            return;
        };
        if tree.get("$className").and_then(Value::as_str) != Some("DataModel") {
            self.warn(
                WarningReason::NotAPlace,
                Some(&file),
                "the tree's root isn't a DataModel, so the project isn't a place and nothing is mapped",
            );
            return;
        }
        // `$path` is relative to the folder holding the project file.
        let base = project
            .relative
            .rsplit_once('/')
            .map_or(".", |(dir, _)| dir)
            .to_string();
        if tree.contains_key("$path") {
            self.warn(
                WarningReason::Unsupported,
                Some("tree"),
                "BetterStudio doesn't support a `$path` on the DataModel itself yet",
            );
        }
        self.rojo_children(roots, naming, &base, "", tree, None);
    }

    /// The children of a tree node at `studio_path` (empty for the DataModel).
    fn rojo_children(
        &mut self,
        roots: &dyn RootCheck,
        naming: Naming,
        base: &str,
        studio_path: &str,
        node: &Map<String, Value>,
        inherited: Option<UnmappedReason>,
    ) {
        for (key, child) in node {
            if key.starts_with('$') {
                continue;
            }
            let child_path = dot_join(studio_path, key);
            let Some(child) = child.as_object() else {
                self.warn(
                    WarningReason::Malformed,
                    Some(&child_path),
                    "a tree entry isn't an object, so it is skipped",
                );
                continue;
            };
            let mut child_inherited = inherited;
            if child_inherited.is_none()
                && let Some(reason) = naming::name_problem(key, naming)
            {
                let warning = if reason == UnmappedReason::NameHasDot {
                    WarningReason::NameHasDot
                } else {
                    WarningReason::InvalidName
                };
                self.warn(
                    warning,
                    Some(&child_path),
                    "a tree key a dot path can't name; files under it aren't mapped",
                );
                child_inherited = Some(reason);
            }
            if child_inherited.is_none() {
                self.register(&child_path);
            }
            self.rojo_node(roots, naming, base, &child_path, child, child_inherited);
        }
    }

    fn rojo_node(
        &mut self,
        roots: &dyn RootCheck,
        naming: Naming,
        base: &str,
        studio_path: &str,
        node: &Map<String, Value>,
        inherited: Option<UnmappedReason>,
    ) {
        for key in node.keys().filter(|k| k.starts_with('$')) {
            match key.as_str() {
                "$path" | "$className" => {}
                "$properties" | "$ignoreUnknownInstances" | "$attributes" => self.warn(
                    WarningReason::Ignored,
                    Some(studio_path),
                    format!("BetterStudio ignores `{key}`"),
                ),
                _ => self.warn(
                    WarningReason::Ignored,
                    Some(studio_path),
                    "an unknown `$` field is ignored",
                ),
            }
        }
        if let Some(path) = node.get("$path") {
            // `$path` is a string, or `{ "optional": "<path>" }`, which may be missing.
            let (given, optional) = match path {
                Value::String(path) => (Some(path.as_str()), false),
                Value::Object(fields) => (fields.get("optional").and_then(Value::as_str), true),
                _ => (None, false),
            };
            match given {
                Some(given) => {
                    self.rojo_path(roots, naming, base, studio_path, given, optional, inherited)
                }
                None => self.warn(
                    WarningReason::Malformed,
                    Some(studio_path),
                    "`$path` isn't a string, so it is skipped",
                ),
            }
        }
        self.rojo_children(roots, naming, base, studio_path, node, inherited);
    }

    #[allow(clippy::too_many_arguments)]
    fn rojo_path(
        &mut self,
        roots: &dyn RootCheck,
        naming: Naming,
        base: &str,
        studio_path: &str,
        given: &str,
        optional: bool,
        inherited: Option<UnmappedReason>,
    ) {
        let input = if std::path::Path::new(given).is_absolute() {
            given.to_string()
        } else {
            roots::join(base, given)
        };
        let Some(resolved) = self.resolve_entry(roots, &input, given) else {
            return;
        };
        let Ok(metadata) = fs::metadata(&resolved.path) else {
            if !optional {
                self.warn(
                    WarningReason::MissingPath,
                    Some(given),
                    format!("`{given}` doesn't exist"),
                );
            }
            return;
        };
        if metadata.is_dir() {
            let mut inherited = inherited;
            if inherited.is_none() && resolved.path.join(super::DEFAULT_PROJECT_FILE).is_file() {
                self.warn(
                    WarningReason::Unsupported,
                    Some(given),
                    "a folder holding a Rojo project file is a nested project, which BetterStudio doesn't support yet; its files aren't mapped",
                );
                inherited = Some(UnmappedReason::Unsupported);
            }
            self.rules.push(Rule {
                relative: resolved.relative.clone(),
                studio_path: studio_path.to_string(),
                is_file: false,
                inherited,
            });
            self.walk(roots, &resolved, studio_path, naming, inherited);
            return;
        }
        let file_name = resolved
            .relative
            .rsplit('/')
            .next()
            .unwrap_or(&resolved.relative)
            .to_string();
        let kind = match naming::classify(&file_name, naming) {
            FileName::Script { kind, .. } | FileName::Init(kind) => kind,
            FileName::UnsupportedScript => {
                self.warn(
                    WarningReason::Unsupported,
                    Some(given),
                    "BetterStudio doesn't support plugin scripts yet, so this file isn't mapped",
                );
                self.add_file(
                    resolved.relative.clone(),
                    FileMapping::Unmapped(UnmappedReason::Unsupported),
                );
                return;
            }
            FileName::NotAScript { .. } => {
                self.warn(
                    WarningReason::Unsupported,
                    Some(given),
                    "`$path` names a file that isn't a script (a model, a project or another file type), which BetterStudio doesn't map",
                );
                return;
            }
        };
        self.rules.push(Rule {
            relative: resolved.relative.clone(),
            studio_path: studio_path.to_string(),
            is_file: true,
            inherited,
        });
        let mapping = match inherited {
            Some(reason) => FileMapping::Unmapped(reason),
            None => FileMapping::Mapped(MappedScript {
                studio_path: studio_path.to_string(),
                class: kind.class,
                run_context: kind.run_context,
            }),
        };
        self.add_file(resolved.relative, mapping);
    }
}
