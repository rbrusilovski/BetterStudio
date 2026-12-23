# 0016. Which outside sources BetterStudio may learn from

- **Status:** accepted (by Rik, 2026-12-23)
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2C (feeds 2D, 2F and 2G)
- **Supersedes:** none. Narrows [0002](0002-build-motion-grade-forge.md) rule 1's sources.

## Why

Spec §16 wants licenses checked before import. Rik says BetterStudio won't be sold and is an internal tool for the team. But this repository is public, so committing something here publishes it. This isn't legal advice. Quotes and 2D's import rules are in [the evidence file](../survey/2C-source-terms.md).

## Decision

Rik or Tay can accept or refuse each row alone. Anything not listed is a no.

| # | Source | Answer | A no becomes a yes with |
|---|---|---|---|
| 1, 2 | Creator docs: 1, prose. 2, code samples | **Yes**, GitHub only | |
| 3a | Engine reference: class, member and enum names, and text | **Yes**, GitHub only | |
| 3b | Its other fields, such as parameter names, types and security | **Yes**, GitHub only, as an accepted risk | |
| 4 | Roblox's API list (`API-Dump.json`) | **No** | An open license |
| 5 | Its copies (Roblox-Client-Tracker, rbx-dom's database, luau-lsp's types) | **No** | Same as 4 |
| 6 | Release notes | **No** | An open license |
| 7 | Luau language docs | **Yes**, GitHub only | |
| 8 | Developer Forum posts | **No** | Author's and Roblox's permission |
| 9 | Studio's MCP server and Assistant text | **No** | An open license |
| 10–13 | The four skill repositories below | **Yes** to each | |
| 14 | Our findings in real Studio, in our own words | **Yes** | |

Also no, until an open license names them: the docs websites (links are fine), `luau-lang/rfcs`, docs pages with their own license, images, other file types, and bulk class listings from Studio.

**The risk in 3b.** Roblox's Terms ban using its content outside its services unless it "expressly authorized" that. For these fields, all we have is Roblox saying people may use the files "in your own projects". That may not cover publishing them. We suggested a no until Roblox answers. On 2026-12-23 Rik accepted the risk instead, with credit C.

**How it was accepted.** On 2026-12-23 Rik accepted 1, 2, 3a, 7 and 10 on this assumption: "Let's just assume that the open license wins over Roblox terms moving forward". Rik accepted 3b and 11 to 14 separately, then the whole record, noes included, by approving its merge (pull request 29).

### What each yes allows

- **Team's machines only:** full copies of rows 1 to 3b, 7 and 10 to 13, and anything built from them, such as 2D's snapshot. Each machine fetches its own. None of it is committed.
- **Public repository:** our own short summaries plus links, and short code samples, from rows 1, 2, 3a, 7, 10, 12 and 13. From row 11, summaries only. From 3b, nothing.
- **Row 14** is already in this repository and the evidence store. It stays public, with each finding's date, test and Studio build, uncredited.

| # | Repository and folder | Last change | Credit |
|---|---|---|---|
| 1, 2 | `Roblox/creator-docs`, `content/en-us/` | 2026-12-19 | 1: A. 2: B, `2023 Roblox Corporation` |
| 3a, 3b | Same, `reference/engine/` | 2026-12-19 | 3a: A. 3b: C |
| 7 | `luau-lang/site`, `src/content/docs/` | 2026-12-18 | B, `2019-2026 Roblox Corporation` and `1994–2019 Lua.org, PUC-Rio.` |
| 10 | `Roblox/roblox-studio-agent-plugin`, `skills/` | 2026-11-10 | B, `2026 Roblox Corporation` |
| 11 | `nonlooped/roblox-suite`, `roblox*/` | 2026-12-11 | B, `2026 nonlooped` |
| 12 | `TabooHarmony/roblox-brain`, `skills/` | 2026-12-02 | B, `2026 TabooHarmony` |
| 13 | `RobLe3/cc-blender-skill`, `plugin/skills/`, `knowledge/` | 2026-10-12 | B, `2026 RobLe3` |

Fetch `https://codeload.github.com/<repository>/tar.gz/refs/heads/main` (`master` for row 7). Dates (UTC) are the files' in rows 1 to 3b, the branch's elsewhere.

- **A**, on each record: `Based on "<title>" (<link>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox.`
- **B**, in a notices file: the link, `Copyright (c)` and the words above, and the full MIT text. Row 7 adds `Luau is a trademark of Roblox Corporation.`
- **C**, on each record: `API data from Roblox's engine reference (<link>). Changed by BetterStudio. Not endorsed by Roblox.`

## What 2D can answer with only the yeses

How-to questions, class and member names and purposes, exact signatures, security, inheritance, Luau, and what we measured. Gaps:

- **Security alone isn't the whole answer.** Show `capabilities` beside it.
- **Deprecation needs the tag (3b) and the message (3a).** Either can be missing.
- **One Studio build per snapshot.** No member dates or class property defaults.
- **Missing isn't proof of absence.** Say "not in Roblox's reference", never "doesn't exist".

## What we didn't choose, and what it costs

We didn't choose the API list, common as it is. Rows 1, 2, 3a, 7 and 10 are a yes because Roblox itself published an open license for them. **The risk:** Roblox's Terms may outweigh those licenses, and then we would have to remove that content. The written docs (1 and 3a) are the weakest of these, and 3b is weaker still.
