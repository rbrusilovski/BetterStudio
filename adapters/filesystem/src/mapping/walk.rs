//! Listing a mapped folder: every Luau file in it, with the Studio path the tool gives it.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::naming::{self, FileName, Naming};
use super::{
    Builder, FileMapping, MAX_FOLDER_DEPTH, MAX_LISTED_ENTRIES, MappedScript, UnmappedReason,
    WarningReason, dot_join,
};
use crate::roots::{self, Resolved, RootCheck};

/// Folders never listed: Git's own and BetterStudio's. Neither holds a game's scripts.
pub(super) const SKIPPED_FOLDERS: &[&str] = &[".git", ".betterstudio"];

/// One folder being listed.
struct Folder {
    /// Absolute, for reading.
    path: PathBuf,
    /// Relative to the project folder, with `/`.
    relative: String,
    /// The Studio path the folder maps to (the folder itself, or the script its `init.*`
    /// makes).
    studio_path: String,
    /// A reason every file in it is unmapped, if any.
    inherited: Option<super::UnmappedReason>,
    depth: usize,
}

impl Builder {
    /// Lists a mapped folder and everything under it. The folder's own Studio path is already
    /// registered by the caller.
    pub(super) fn walk(
        &mut self,
        roots: &dyn RootCheck,
        dir: &Resolved,
        studio_path: &str,
        naming: Naming,
        inherited: Option<UnmappedReason>,
    ) {
        let mut visited = HashSet::new();
        visited.insert(dir.path.clone());
        self.walk_folder(
            roots,
            naming,
            Folder {
                path: dir.path.clone(),
                relative: dir.relative.clone(),
                studio_path: studio_path.to_string(),
                inherited,
                depth: 0,
            },
            &mut visited,
        );
    }

    fn walk_folder(
        &mut self,
        roots: &dyn RootCheck,
        naming: Naming,
        folder: Folder,
        visited: &mut HashSet<PathBuf>,
    ) {
        let Ok(read) = fs::read_dir(&folder.path) else {
            self.warn(
                WarningReason::MissingPath,
                Some(&folder.relative),
                format!("`{}` can't be listed", folder.relative),
            );
            return;
        };
        let mut names: Vec<(String, PathBuf)> = Vec::new();
        for entry in read.flatten() {
            self.listed += 1;
            if self.listed == MAX_LISTED_ENTRIES {
                self.warn(
                    WarningReason::TooMany,
                    None,
                    format!("listing stopped after {MAX_LISTED_ENTRIES} entries"),
                );
            }
            if self.listed >= MAX_LISTED_ENTRIES {
                return;
            }
            match entry.file_name().into_string() {
                Ok(name) => names.push((name, entry.path())),
                Err(raw) => {
                    let shown = raw.to_string_lossy().into_owned();
                    self.warn(
                        WarningReason::InvalidName,
                        Some(&roots::join(&folder.relative, &shown)),
                        "the name isn't valid UTF-8, so it isn't listed",
                    );
                }
            }
        }
        names.sort();

        // More than one init script in a folder: none of them maps.
        let inits = names
            .iter()
            .filter(|(name, path)| {
                matches!(naming::classify(name, naming), FileName::Init(_)) && !path.is_dir()
            })
            .count();

        for (name, path) in names {
            let relative = roots::join(&folder.relative, &name);
            let Ok(link_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let is_luau = naming::is_luau_file(&name);
            // A link is followed only after the root check says where it leads.
            let (is_dir, real) = if link_meta.file_type().is_symlink() {
                let refusal = match roots.resolve(&relative) {
                    Ok(resolved) if resolved.in_project_folder() => None,
                    Ok(_) => Some(UnmappedReason::OutsideProjectFolder),
                    Err(_) => Some(UnmappedReason::PathOutsideProject),
                };
                if let Some(reason) = refusal {
                    let warning = if reason == UnmappedReason::PathOutsideProject {
                        WarningReason::PathOutsideProject
                    } else {
                        WarningReason::OutsideProjectFolder
                    };
                    self.warn(
                        warning,
                        Some(&relative),
                        format!("`{relative}` is a link that leads outside the project folder, so it isn't followed"),
                    );
                    if is_luau {
                        self.add_file(relative, FileMapping::Unmapped(reason));
                    }
                    continue;
                }
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                (meta.is_dir(), fs::canonicalize(&path).ok())
            } else {
                (link_meta.is_dir(), None)
            };

            if is_dir {
                if SKIPPED_FOLDERS.contains(&name.as_str()) {
                    continue;
                }
                self.child_folder(
                    roots,
                    naming,
                    &folder,
                    (name, path, relative, real),
                    visited,
                );
                continue;
            }

            match naming::classify(&name, naming) {
                FileName::Script { name: script, kind } => {
                    let reason = folder
                        .inherited
                        .or_else(|| naming::name_problem(&script, naming));
                    let studio_path = dot_join(&folder.studio_path, &script);
                    let mapping = match reason {
                        Some(reason) => FileMapping::Unmapped(reason),
                        None => {
                            self.register(&studio_path);
                            FileMapping::Mapped(MappedScript {
                                studio_path,
                                class: kind.class,
                                run_context: kind.run_context,
                            })
                        }
                    };
                    self.add_file(relative, mapping);
                }
                FileName::Init(kind) => {
                    let reason = folder.inherited.or(if inits > 1 {
                        Some(UnmappedReason::DuplicateInit)
                    } else if folder.studio_path.is_empty() {
                        Some(UnmappedReason::Unsupported)
                    } else {
                        None
                    });
                    let mapping = match reason {
                        Some(reason) => FileMapping::Unmapped(reason),
                        None => FileMapping::Mapped(MappedScript {
                            studio_path: folder.studio_path.clone(),
                            class: kind.class,
                            run_context: kind.run_context,
                        }),
                    };
                    self.add_file(relative, mapping);
                }
                FileName::UnsupportedScript => {
                    self.warn(
                        WarningReason::Unsupported,
                        Some(&relative),
                        "BetterStudio doesn't support plugin scripts yet, so this file isn't mapped",
                    );
                    self.add_file(relative, FileMapping::Unmapped(UnmappedReason::Unsupported));
                }
                FileName::NotAScript { instance } => {
                    if naming::is_meta_file(&name) {
                        self.warn(
                            WarningReason::Ignored,
                            Some(&relative),
                            "BetterStudio doesn't apply meta files yet; a meta file can set Disabled, which the integration check then reports",
                        );
                    } else if name.ends_with(".project.json") || name.ends_with(".project.jsonc") {
                        self.warn(
                            WarningReason::Unsupported,
                            Some(&relative),
                            "BetterStudio doesn't support nested Rojo projects yet",
                        );
                    }
                    if let Some(instance) = instance
                        && folder.inherited.is_none()
                        && naming::name_problem(&instance, naming).is_none()
                    {
                        self.register(&dot_join(&folder.studio_path, &instance));
                    }
                }
            }
        }
    }

    /// Lists a folder inside a mapped folder. `child` is its name, absolute path, relative
    /// path and, for a link, where it really is.
    fn child_folder(
        &mut self,
        roots: &dyn RootCheck,
        naming: Naming,
        parent: &Folder,
        child: (String, PathBuf, String, Option<PathBuf>),
        visited: &mut HashSet<PathBuf>,
    ) {
        let (name, path, relative, real) = child;
        if parent.depth + 1 > MAX_FOLDER_DEPTH {
            self.warn(
                WarningReason::TooMany,
                Some(&relative),
                format!("folders more than {MAX_FOLDER_DEPTH} levels below a mapping entry aren't listed"),
            );
            return;
        }
        // A linked folder seen before (a loop of links) isn't listed again.
        if let Some(real) = &real
            && !visited.insert(real.clone())
        {
            return;
        }
        let mut inherited = parent
            .inherited
            .or_else(|| naming::name_problem(&name, naming));
        if inherited.is_none() && matches!(naming, Naming::Rojo { .. }) && has_project_file(&path) {
            self.warn(
                WarningReason::Unsupported,
                Some(&relative),
                "a folder holding a Rojo project file is a nested project, which BetterStudio doesn't support yet; its files aren't mapped",
            );
            inherited = Some(UnmappedReason::Unsupported);
        }
        let studio_path = dot_join(&parent.studio_path, &name);
        if inherited.is_none() {
            self.register(&studio_path);
        }
        self.walk_folder(
            roots,
            naming,
            Folder {
                path,
                relative,
                studio_path,
                inherited,
                depth: parent.depth + 1,
            },
            visited,
        );
    }
}

fn has_project_file(dir: &Path) -> bool {
    dir.join(super::DEFAULT_PROJECT_FILE).is_file()
}
