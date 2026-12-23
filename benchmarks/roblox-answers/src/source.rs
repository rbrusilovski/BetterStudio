//! Which page a link names, so the same page counts as the same source however it is linked: on
//! GitHub at any commit, as a raw file, or on Roblox's or Luau's website.

/// The sources decision 0016 accepts, and this repository for BetterStudio's own findings: the
/// GitHub repository, and the folder its pages are in.
const REPOSITORIES: [(&str, &str); 7] = [
    ("roblox/creator-docs", "content/en-us/"),
    ("luau-lang/site", "src/content/docs/"),
    ("roblox/roblox-studio-agent-plugin", "skills/"),
    ("nonlooped/roblox-suite", "roblox"),
    ("tabooharmony/roblox-brain", "skills/"),
    ("roble3/cc-blender-skill", ""),
    ("rbrusilovski/betterstudio", ""),
];

/// The page a link names, as `repository:path`, or `None` when it isn't a page in an accepted
/// source. Letter case, the commit, the file ending and any `#part` don't matter.
pub fn page(link: &str) -> Option<String> {
    let link = link.trim();
    let link = link.split(['#', '?']).next()?.to_lowercase();
    let (host, path) = link.strip_prefix("https://")?.split_once('/')?;
    let path = path.trim_end_matches('/');
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    let (repository, path) = match host {
        "create.roblox.com" => {
            let path = path.strip_prefix("docs/")?;
            (
                REPOSITORIES[0].0,
                path.strip_prefix("en-us/").unwrap_or(path),
            )
        }
        "luau.org" => (REPOSITORIES[1].0, path),
        "github.com" | "raw.githubusercontent.com" => {
            let (repository, folder) = REPOSITORIES
                .iter()
                .find(|(name, _)| path.strip_prefix(name).is_some_and(|r| r.starts_with('/')))?;
            let mut rest = &path[repository.len() + 1..];
            if host == "github.com" {
                rest = ["blob/", "tree/", "raw/"]
                    .iter()
                    .find_map(|v| rest.strip_prefix(v))?;
            }
            // A branch can also be written out in full.
            rest = rest.strip_prefix("refs/heads/").unwrap_or(rest);
            let file = rest.split_once('/')?.1;
            let inside = file.strip_prefix(folder)?;
            // Only the two repositories with a website drop their folder, to match its links.
            let website = REPOSITORIES[..2].iter().any(|(name, _)| name == repository);
            (*repository, if website { inside } else { file })
        }
        _ => return None,
    };
    let path = [".yaml", ".mdx", ".md"]
        .iter()
        .find_map(|ending| path.strip_suffix(ending))
        .unwrap_or(path);
    let path = path.strip_suffix("/index").unwrap_or(path);
    (!path.is_empty()).then(|| format!("{repository}:{path}"))
}

#[cfg(test)]
mod tests {
    use super::page;

    #[test]
    fn one_page_however_it_is_linked() {
        let wanted = Some("roblox/creator-docs:reference/engine/classes/workspace".to_owned());
        for link in [
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Workspace.yaml",
            "https://github.com/Roblox/creator-docs/blob/0123abc/content/en-us/reference/engine/classes/Workspace.yaml#L4",
            "https://raw.githubusercontent.com/Roblox/creator-docs/refs/heads/main/content/en-us/reference/engine/classes/Workspace.yaml",
            "https://create.roblox.com/docs/reference/engine/classes/Workspace#Gravity",
            "https://create.roblox.com/docs/en-us/reference/engine/classes/Workspace/",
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
            page(
                "https://github.com/Roblox/creator-docs/blob/main/content/en-us/cloud-services/data-stores/index.md"
            )
        );
    }

    #[test]
    fn other_links_name_no_page() {
        for link in [
            "",
            "Workspace",
            "http://create.roblox.com/docs/studio/mcp",
            "https://create.roblox.com/docs",
            "https://create.roblox.com/store/asset/1",
            "https://devforum.roblox.com/t/1",
            "https://github.com/Roblox/creator-docs",
            "https://github.com/Roblox/creator-docs/blob/main/README.md",
            "https://github.com/Roblox/creator-docs-fake/blob/main/content/en-us/studio/mcp.md",
            "https://github.com/Roblox/creator-docs/blob/main/content/en-us/../secret.md",
            "https://evil.example/https://create.roblox.com/docs/studio/mcp",
        ] {
            assert_eq!(page(link), None, "{link}");
        }
    }
}
