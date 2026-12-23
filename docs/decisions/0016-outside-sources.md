# 0016. Which outside sources BetterStudio may learn from

- **Status:** proposed
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2C (feeds 2D, 2F and 2G)
- **Supersedes:** none. Narrows what [0002](0002-build-motion-grade-forge.md) rule 1 may take from its rows 4, 5, 6 and 15.

## Why

Spec §16 wants source access, license and freshness checked before anything is imported. This assumes BetterStudio is public and may be sold. It is a careful reading by an agent, not legal advice. Quotes, links and dates are in [the evidence file](../survey/2C-source-terms.md), under the numbers below.

## Decision

Rik or Tay can accept or refuse each row alone. **A source that isn't listed is a no.**

| # | Source | Answer | What would make a no a yes |
|---|---|---|---|
| 1 | Creator docs, prose | **Yes**, from GitHub only | |
| 2 | Creator docs, code samples | **Yes**, from GitHub only | |
| 3 | Engine API reference | **Yes**, the `.yaml` files on GitHub | |
| 4 | Roblox's API list (`API-Dump.json`) | **No** | Roblox licensing the file for reuse |
| 5 | Copies of it: Roblox-Client-Tracker, rbx-dom's database, luau-lsp's type files | **No** | Same as 4: they can't license Roblox's data |
| 6 | Release notes | **No** | Roblox adding them to its open repository |
| 7 | Luau language docs | **Yes**, from GitHub only | |
| 8 | Developer Forum posts | **No** | The author's permission, and Roblox's to collect it |
| 9 | What Studio's MCP server and Assistant skills say | **No** | Roblox publishing that text under an open license |
| 10 | `Roblox/roblox-studio-agent-plugin` | **Yes** | |
| 11 | `nonlooped/roblox-suite` | **Yes** | |
| 12 | `TabooHarmony/roblox-brain` | **Yes** | |
| 13 | `RobLe3/cc-blender-skill` | **Yes** | |
| 14 | What BetterStudio found out itself in real Studio | **Yes**, in our own words | |

Also **no**: the same docs on `create.roblox.com` and `luau.org` (no open license, and Roblox's terms bar harvesting content for AI; links are fine), images and logos in any row, and `luau-lang/rfcs` until it has a license file.

### What each yes allows

- **Store:** a working copy of the text, samples and data files, on our machines. Anything committed to this public repository counts as shipped.
- **Ship:** short summaries of our own plus links, as the spec says, and short code samples, changed or not. From row 3, also the exact names, signatures, tags, security, capabilities and deprecation notes. Row 14 ships whole, with its test and Studio build.

| # | Repository (branch) and folder | Last push | Credit |
|---|---|---|---|
| 1, 2 | `Roblox/creator-docs` (`main`), `content/en-us/` | 2026-12-22 | 1: A. 2: B, `Copyright (c) 2023 Roblox Corporation` |
| 3 | Same, `content/en-us/reference/engine/` | 2026-12-22 | A |
| 7 | `luau-lang/site` (`master`), `src/content/docs/` | 2026-12-18 | B, `Copyright (c) 2019-2026 Roblox Corporation` and `Copyright (c) 1994–2019 Lua.org, PUC-Rio.` Add `Luau is a trademark of Roblox Corporation.` |
| 10 | As named (`main`) | 2026-12-18 | B, `Copyright (c) 2026 Roblox Corporation` |
| 11 | As named (`main`) | 2026-12-17 | B, `Copyright (c) 2026 nonlooped` |
| 12 | As named (`main`) | 2026-12-02 | B, `Copyright (c) 2026 TabooHarmony` |
| 13 | As named (`main`) | 2026-10-12 | B, `Copyright (c) 2026 RobLe3` |
| 14 | This repository and the evidence store | Per finding | None |

A program fetches `https://codeload.github.com/<repository>/tar.gz/refs/heads/<branch>`.

- **Credit A**, on each record: `Based on "<page title>" (<link to the file>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox.`
- **Credit B**, in a notices file that ships with the product: the repository's link, the copyright line above, then the full MIT text from its license file.

### Rules for 2D's importer

1. Skip any docs page that names its own license. Three do today, listed in the evidence file.
2. Before each import, compare the license files with the fingerprints in the evidence file. If one changed, stop and ask.
3. In rows 11 to 13, a claim resting on a source that is a no here is a lead to test, not a record.
4. Row 14 excludes text copied from Studio and any bulk listing of its classes. Those are rows 9 and 4.

## What 2D can answer with only the yeses

**Exactly, from row 3:** names, types, parameters, returns, inheritance, tags, security and deprecation. **Also:** how-to questions (1, 2), Luau itself (7), and what we measured (14).

**Gaps:**

- **Missing isn't proof of absence.** The reference doesn't promise to be complete, so 2D may say "not in Roblox's reference", never "doesn't exist". This matters most for 2F.
- **No engine version** in the files. Records give the snapshot date, not a Studio build.
- **Security alone misleads.** `Script.Source` says security `None`, but its `capabilities` say `PluginOrOpenCloud`. Show both. Datatypes and libraries have no security field at all.
- **No property defaults** on any of the 12 classes with properties we checked. Only real Studio can supply them.
- **No history.** 2D can say two snapshots differ, not when something changed.

## What we didn't choose

- **Using the API list because everyone does.** Common use isn't permission, and row 3 answers the exact lookups.
- **Reading the website instead.** It invites AI agents to read it, but that isn't a license to store and ship.

## What it costs

- **Row 3 rests on a reading.** Roblox licenses "prose" and "code samples", and the fields are neither. We say yes because Roblox says of these files that we may "use them in your own projects". Refuse row 3 and 2D has no exact lookups.
- We can't add terms or locks that stop people reusing the CC BY parts.
- 0002 plans to use the rbx-dom library. Its file reader depends on the database in row 5, so check that before adding it.
- Revisit if a license file changes, or if Roblox licenses rows 4 or 6.
