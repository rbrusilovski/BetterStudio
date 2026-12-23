# 0016. Which outside sources BetterStudio may learn from

- **Status:** proposed
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2C (feeds 2D, 2F and 2G)
- **Supersedes:** none. Narrows [0002](0002-build-motion-grade-forge.md) rule 1's sources.

## Why

Spec §16 wants every source's license checked before import. This assumes BetterStudio is public and may be sold. It isn't legal advice. Quotes, links and dates are in [the evidence file](../survey/2C-source-terms.md), under the same numbers.

## Decision

Rik or Tay can accept or refuse each row alone. **A source that isn't listed is a no.**

| # | Source | Answer | What would make a no a yes |
|---|---|---|---|
| 1, 2 | Creator docs: 1, prose. 2, code samples | **Yes** to each, from GitHub only | |
| 3a | Engine API reference, written parts (summaries, descriptions, deprecation messages) | **Yes**, from GitHub only | |
| 3b | Engine API reference, data fields (types, parameters, tags, security, capabilities) | **No**, unless Rik or Tay accept the exception below | Roblox saying these fields may be redistributed |
| 4 | Roblox's API list (`API-Dump.json`) | **No** | Roblox licensing the file for reuse |
| 5 | Copies of it: Roblox-Client-Tracker, rbx-dom's database, luau-lsp's type files | **No** | Same as 4: they can't license Roblox's data |
| 6 | Release notes | **No** | Roblox adding them to its open repository |
| 7 | Luau language docs | **Yes**, from GitHub only | |
| 8 | Developer Forum posts | **No** | The author's permission, and Roblox's to collect it |
| 9 | What Studio's MCP server and Assistant skills say | **No** | Roblox publishing that text under an open license |
| 10, 11, 12, 13 | `Roblox/roblox-studio-agent-plugin`, `nonlooped/roblox-suite`, `TabooHarmony/roblox-brain`, `RobLe3/cc-blender-skill` | **Yes** to each | |
| 14 | What BetterStudio found out itself in real Studio | **Yes**, in our own words | |

Other noes, and what would change them:

- **`create.roblox.com`, `luau.org` and `luau-lang/rfcs`:** an open license there. Linking is fine.
- **Docs pages with their own license** (three kits and `education/`)**:** Roblox putting them under CC BY 4.0.
- **Images, logos and all other file types:** a license that names them. **A bulk class listing read out of Studio:** same as row 4.

### The exception for row 3b

Roblox says twice that people may use these files "in your own projects", but not that they may pass them on or sell them. Unclear means no. If Rik or Tay accept that risk, we store and ship the fields with credit A. We suggest accepting: 2D has no other source for exact lookups.

### What each yes allows

- **Store:** a working copy of the text and code files in the named folders, on our machines. From row 3a, keep only the written parts, each member's name and the `STUDIO_VERSION` build. Anything committed here is public, so it counts as shipped.
- **Ship:** short summaries of our own plus links, as the spec says. Also short code samples, changed or not, except from row 11. Row 14 ships whole, with its test and Studio build.

| # | Repository (branch) and folder | Last change | Credit |
|---|---|---|---|
| 1, 2, 3a | `Roblox/creator-docs` (`main`), `content/en-us/`. 3a is in `reference/engine/` | 2026-12-19 | 1, 3a: A. 2: B, `Copyright (c) 2023 Roblox Corporation` |
| 7 | `luau-lang/site` (`master`), `src/content/docs/` | 2026-12-18 | B, `Copyright (c) 2019-2026 Roblox Corporation` and `Copyright (c) 1994–2019 Lua.org, PUC-Rio.` Add `Luau is a trademark of Roblox Corporation.` |
| 10 | As named (`main`), `skills/` | 2026-11-10 | B, `Copyright (c) 2026 Roblox Corporation` |
| 11 | As named (`main`), `roblox*/` | 2026-12-11 | B, `Copyright (c) 2026 nonlooped` |
| 12 | As named (`main`), `skills/` | 2026-12-02 | B, `Copyright (c) 2026 TabooHarmony` |
| 13 | As named (`main`), `plugin/skills/`, `knowledge/` | 2026-10-12 | B, `Copyright (c) 2026 RobLe3` |
| 14 | This repository and the evidence store | Per finding | None |

Dates (UTC) are the folder's in rows 1 to 3a, the branch's elsewhere. Fetch from `https://codeload.github.com/<repository>/tar.gz/refs/heads/<branch>`.

- **Credit A**, on each record, with no added terms or locks on the CC BY parts: `Based on "<title>" (<link to the file>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox.` The title is the page's `title`, or `name` in row 3a.
- **Credit B**, in a notices file that ships with the product: the repository's link, the copyright line above, then the full MIT text from its license file.

### Rules for 2D's importer

1. Skip any page that names its own license. A notice on an `index.md` covers its whole folder. The evidence file lists today's pages.
2. Before each import, check the license fingerprints and that the README sentences quoted in the evidence file are still there. If anything changed, stop and ask.
3. In rows 10 to 13, anything taken from another source follows that source's row for storing, shipping and credit. If that is a no, a claim is only a lead to test.

## What 2D can answer with only the yeses

How-to questions (1, 2), what a class or member is called and does (3a), Luau itself (7), and what we measured (14). The gaps:

- **Without 3b, no exact signatures, security or inheritance,** and no sign of the 210 deprecations (of 642) that have a tag but no message. With it, all of these are exact.
- **Security alone misleads.** `Script.Source` has security `None` but capability `PluginOrOpenCloud`. Show both.
- **Missing isn't proof of absence.** 2D (and 2F) may say "not in Roblox's reference", never "doesn't exist".
- **One Studio build per snapshot,** in the folder's `STUDIO_VERSION` file. Every record should show it. Nothing dates single members.
- **No class property defaults,** and most code samples are only an ID.

## What we didn't choose

The API list because everyone uses it, or the website because it invites AI agents. Neither is a license.

## What it costs

Rows 1 to 3a rely on the open licenses holding despite Roblox's stricter Terms. The evidence file says why.
