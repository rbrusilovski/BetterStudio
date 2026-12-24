//! Which page a link names, so the same page counts as the same source however it is linked: on
//! GitHub at any commit, as a raw file, or on Roblox's or Luau's website.

use std::collections::BTreeSet;

/// One accepted repository: its name, the folder its pages are in, and whether it has a website
/// whose addresses leave that folder out. Decision 0016's rows, and the folders of this repository
/// with the records of BetterStudio's own findings.
const PLACES: [(&str, &str, bool); 9] = [
    ("roblox/creator-docs", "content/en-us/", true),
    ("luau-lang/site", "src/content/docs/", true),
    ("roblox/roblox-studio-agent-plugin", "skills/", false),
    ("nonlooped/roblox-suite", "roblox", false),
    ("tabooharmony/roblox-brain", "skills/", false),
    ("roble3/cc-blender-skill", "plugin/skills/", false),
    ("roble3/cc-blender-skill", "knowledge/", false),
    ("rbrusilovski/betterstudio", "docs/", false),
    ("rbrusilovski/betterstudio", "roadmap/plans/", false),
];

/// Creator docs pages 0016's evidence says to skip, and release notes (row 6).
const CREATOR_DOCS_LEFT_OUT: [&str; 7] = [
    "education/",
    "release-notes/",
    "resources/battle-royale/",
    "resources/npc-kit/",
    "resources/weapons-kit/",
    "resources/limited-use-license/",
    "resources/builder-font-license/",
];

const REFERENCE: &str = "reference/engine";
const CODE: [&str; 3] = [".lua", ".luau", ".py"];

/// The page a link names, as `repository:path`, or `None` when it isn't in a folder and of a file
/// type that decision 0016 accepts. Letter case, the commit, a page's file ending and any `#part`
/// don't matter. It can't tell whether the page is real: [`Pages`] does.
pub fn page(link: &str) -> Option<String> {
    // A link copied out of a sentence can bring its full stop or bracket along.
    let link = link.trim().trim_end_matches(['.', ',', ';', ')', '>']);
    let link = link.split(['#', '?']).next()?.to_lowercase();
    let (host, path) = link.strip_prefix("https://")?.split_once('/')?;
    let path = path.trim_end_matches('/');
    let odd = |part: &str| part.is_empty() || part.starts_with('.') || part.contains(['%', '\\']);
    if path.split('/').any(odd) {
        return None;
    }
    match host {
        "create.roblox.com" => {
            let path = path.strip_prefix("docs/")?;
            // Roblox serves every page as Markdown too.
            let path = path.strip_suffix(".md").unwrap_or(path);
            website(PLACES[0].0, path.strip_prefix("en-us/").unwrap_or(path))
        }
        "luau.org" => website(PLACES[1].0, path),
        "github.com" | "raw.githubusercontent.com" => {
            let mut parts = path.splitn(3, '/');
            let repository = format!("{}/{}", parts.next()?, parts.next()?);
            let mut rest = parts.next()?;
            let mut folder = false;
            if host == "github.com" {
                let (view, after) = rest.split_once('/')?;
                folder = view == "tree";
                if !folder && view != "blob" && view != "raw" {
                    return None;
                }
                rest = after;
            }
            // A branch can also be written out in full.
            let file = rest
                .strip_prefix("refs/heads/")
                .unwrap_or(rest)
                .split_once('/')?
                .1;
            let (repository, inside_of, has_website) = PLACES
                .into_iter()
                .find(|(name, inside_of, _)| *name == repository && file.starts_with(inside_of))?;
            let path = if has_website {
                &file[inside_of.len()..]
            } else {
                file
            };
            if folder {
                return reference_folder(repository, path);
            }
            let ending = [".yaml", ".mdx", ".md"]
                .into_iter()
                .find(|e| path.ends_with(e));
            let in_reference = repository == PLACES[0].0 && path.starts_with(REFERENCE);
            match ending {
                Some(".yaml") if !in_reference => None,
                Some(ending) => accepted(repository, &path[..path.len() - ending.len()]),
                None if CODE.iter().any(|e| path.ends_with(e)) => accepted(repository, path),
                None => None,
            }
        }
        _ => None,
    }
}

/// A page by its website address, which has no file ending.
fn website(repository: &'static str, path: &str) -> Option<String> {
    if path.rsplit('/').next()?.contains('.') {
        return None;
    }
    reference_folder(repository, path).or_else(|| accepted(repository, path))
}

/// Whether a page, as [`page`] names it, is a whole folder of the engine reference.
pub fn is_folder(page: &str) -> bool {
    page.split_once(':')
        .is_some_and(|(repository, path)| reference_folder(repository, path).is_some())
}

/// A folder of the engine reference, which is where an API that isn't there would be.
fn reference_folder(repository: &str, path: &str) -> Option<String> {
    let inside = path.strip_prefix(REFERENCE)?;
    let one_deep = inside.is_empty() || inside.starts_with('/') && !inside[1..].contains('/');
    (repository == PLACES[0].0 && one_deep).then(|| format!("{repository}:{path}"))
}

fn accepted(repository: &str, path: &str) -> Option<String> {
    let path = path.strip_suffix("/index").unwrap_or(path);
    let slashed = format!("{path}/");
    let left_out = match repository {
        "roblox/creator-docs" => {
            CREATOR_DOCS_LEFT_OUT
                .iter()
                .any(|out| slashed.starts_with(out))
                || (slashed.starts_with("reference/") && !slashed.starts_with("reference/engine/"))
        }
        "luau-lang/site" => false,
        // Of the plans, only what was measured.
        "rbrusilovski/betterstudio" => path.starts_with("roadmap/") && !path.contains("/evidence/"),
        // The skill repositories: only files inside a named folder, and no tests.
        _ => !path.contains('/') || ["/tests/", "/evals/"].iter().any(|t| slashed.contains(t)),
    };
    (!path.is_empty() && !left_out).then(|| format!("{repository}:{path}"))
}

/// The pages that really exist, from a list with one link on each line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pages(BTreeSet<String>);

impl Pages {
    /// Reads the list. Empty lines, lines starting with `#`, and files 0016 doesn't accept are
    /// skipped, so it can be a plain listing of the repositories' files.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut pages = BTreeSet::new();
        for page in text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(page)
        {
            // The folders a reference page is in are real too.
            if let Some((repository, path)) = page.split_once(':')
                && let Some((folder, _)) = path.rsplit_once('/')
                && folder.starts_with(REFERENCE)
            {
                pages.insert(format!("{repository}:{REFERENCE}"));
                pages.insert(format!("{repository}:{folder}"));
            }
            pages.insert(page);
        }
        if pages.is_empty() {
            return Err("the list of pages names no page in an accepted source".to_owned());
        }
        Ok(Self(pages))
    }

    /// The folders of the accepted repositories that nothing on the list is in. An answer that
    /// links to one of them would count as one with an invented link.
    pub fn missing(&self) -> Vec<String> {
        let has = |(repository, folder, has_website): &(&str, &str, bool)| {
            let start = match has_website {
                true => format!("{repository}:"),
                false => format!("{repository}:{folder}"),
            };
            self.0.iter().any(|page| page.starts_with(&start))
        };
        let missing = PLACES.iter().filter(|place| !has(place));
        missing
            .map(|(repository, folder, _)| format!("{repository}/{folder}"))
            .collect()
    }

    /// The page a link names, if it is on the list.
    pub fn real(&self, link: &str) -> Option<String> {
        page(link).filter(|page| self.0.contains(page))
    }
}

#[cfg(test)]
mod tests {
    use super::{Pages, page};

    const DOCS: &str = "https://github.com/Roblox/creator-docs/blob/main/content/en-us/";

    #[test]
    fn one_page_however_it_is_linked() {
        let wanted = Some("roblox/creator-docs:reference/engine/classes/workspace".to_owned());
        for link in [
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Workspace.yaml",
            "https://github.com/Roblox/creator-docs/blob/0123abc/content/en-us/reference/engine/classes/Workspace.yaml#L4",
            "https://raw.githubusercontent.com/Roblox/creator-docs/refs/heads/main/content/en-us/reference/engine/classes/Workspace.yaml",
            "https://create.roblox.com/docs/reference/engine/classes/Workspace#Gravity",
            "https://create.roblox.com/docs/en-us/reference/engine/classes/Workspace/",
            "https://create.roblox.com/docs/reference/engine/classes/Workspace.md",
            "https://create.roblox.com/docs/reference/engine/classes/Workspace).",
        ] {
            assert_eq!(page(link), wanted, "{link}");
        }
        assert_eq!(
            page("https://luau.org/types/basic-types"),
            page(
                "https://github.com/luau-lang/site/blob/master/src/content/docs/types/basic-types.md"
            )
        );
        assert_eq!(
            page("https://create.roblox.com/docs/cloud-services/data-stores"),
            page(&format!("{DOCS}cloud-services/data-stores/index.md"))
        );
        assert_eq!(
            page("https://create.roblox.com/docs/reference/engine/classes"),
            page(
                "https://github.com/Roblox/creator-docs/tree/main/content/en-us/reference/engine/classes"
            )
        );
        for link in [
            "https://github.com/nonlooped/roblox-suite/blob/main/roblox-animation/SKILL.md",
            "https://github.com/RobLe3/cc-blender-skill/blob/main/plugin/skills/a/b.py",
            "https://github.com/RobLe3/cc-blender-skill/blob/main/knowledge/a.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/docs/decisions/0009-script-sync.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/roadmap/plans/a/evidence/b/c.md",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/assets/a.py",
        ] {
            assert!(page(link).is_some(), "{link}");
        }
    }

    #[test]
    fn only_what_0016_accepts() {
        for link in [
            "",
            "Workspace",
            "http://create.roblox.com/docs/studio/mcp",
            "https://create.roblox.com/docs",
            "https://create.roblox.com/store/asset/1",
            "https://create.roblox.com/docs/release-notes/release-notes-730",
            "https://create.roblox.com/docs/education/a",
            "https://create.roblox.com/docs/resources/battle-royale/the-storm",
            "https://create.roblox.com/docs/resources/weapons-kit",
            "https://create.roblox.com/docs/resources/npc-kit/a",
            "https://create.roblox.com/docs/resources/limited-use-license",
            "https://create.roblox.com/docs/resources/builder-font-license",
            "https://create.roblox.com/docs/reference/cloud/a",
            "https://create.roblox.com/docs/assets/a.png",
            "https://devforum.roblox.com/t/1",
            "https://github.com/Roblox/creator-docs",
            "https://github.com/Roblox/creator-docs/blob/main/README.md",
            "https://github.com/Roblox/creator-docs/tree/main/content/en-us/studio",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/assets/a.png",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/a.yaml",
            "https://github.com/Roblox/creator-docs-fake/blob/main/content/en-us/studio/mcp.md",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/../secret.md",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/%2e%2e/secret.md",
            "https://github.com/nonlooped/roblox-suite/blob/main/types/README.md",
            "https://github.com/nonlooped/roblox-suite/blob/main/roblox.md",
            "https://github.com/RobLe3/cc-blender-skill/blob/main/README.md",
            "https://github.com/TabooHarmony/roblox-brain/blob/main/skills/a/tests/b.md",
            "https://github.com/TabooHarmony/roblox-brain/blob/main/skills/a/evals/b.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/LICENSE",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/README.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/roadmap/ROADMAP.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/roadmap/plans/a/PLAN.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/roadmap/evidence/a.md",
            "https://github.com/rbrusilovski/BetterStudio/blob/main/roadmap/plans/a/evidence.md",
            "https://create.roblox.com/docs/assets/a.py",
            "https://evil.example/https://create.roblox.com/docs/studio/mcp",
        ] {
            assert_eq!(page(link), None, "{link}");
        }
    }

    #[test]
    fn a_page_has_to_be_on_the_list() {
        let list = format!(
            "# pages\n\n{DOCS}studio/mcp.md\n{DOCS}assets/a.png\n{DOCS}reference/engine/classes/Workspace.yaml\n"
        );
        let pages = Pages::read(&list).unwrap();
        for real in [
            "https://create.roblox.com/docs/studio/mcp",
            "https://create.roblox.com/docs/reference/engine/classes/Workspace",
            "https://create.roblox.com/docs/reference/engine/classes",
            "https://create.roblox.com/docs/reference/engine",
        ] {
            assert!(pages.real(real).is_some(), "{real}");
        }
        for invented in [
            "https://create.roblox.com/docs/not/a/real/page",
            "https://create.roblox.com/docs/studio",
            "https://create.roblox.com/docs/reference/engine/enums",
            "https://create.roblox.com/docs/reference/engine/classes/Blorp",
        ] {
            assert_eq!(pages.real(invented), None, "{invented}");
        }
        assert!(Pages::read("# nothing\n").is_err());
        let missing = pages.missing();
        assert_eq!(missing.len(), 8, "{missing:?}");
        assert!(missing.contains(&"rbrusilovski/betterstudio/roadmap/plans/".to_owned()));
    }
}
