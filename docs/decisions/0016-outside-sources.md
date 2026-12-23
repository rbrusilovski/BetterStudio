# 0016. Which outside sources BetterStudio may learn from

- **Status:** proposed
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2C (feeds 2D, 2F and 2G)
- **Supersedes:** none. Narrows [0002](0002-build-motion-grade-forge.md) rule 1's sources.

## Why

Spec §16 wants licenses checked before import. We assume BetterStudio is public and may be sold. This isn't legal advice. Quotes, reasons and 2D's import rules are in [the evidence file](../survey/2C-source-terms.md).

## Decision

Rik or Tay can accept or refuse each row alone. A source that isn't listed is a no.

| # | Source | Answer | What would make a no a yes |
|---|---|---|---|
| 1, 2 | Creator docs: 1, prose. 2, code samples | **Yes** to each, from GitHub only | |
| 3a | Engine reference: names and written text | **Yes**, from GitHub only | |
| 3b | Engine reference: every other field (types, security, tags and so on) | **No**, but see the exception | Roblox allowing redistribution |
| 4 | Roblox's API list (`API-Dump.json`) | **No** | Roblox licensing it for reuse |
| 5 | Its copies: Roblox-Client-Tracker, rbx-dom's database, luau-lsp's types | **No** | Same as 4 |
| 6 | Release notes | **No** | Roblox adding them to its open repository |
| 7 | Luau language docs | **Yes**, from GitHub only | |
| 8 | Developer Forum posts | **No** | The author's permission, and Roblox's |
| 9 | Text from Studio's MCP server and Assistant | **No** | An open license on that text |
| 10 to 13 | The four skill repositories below | **Yes** to each | |
| 14 | Our own findings in real Studio | **Yes**, in our own words | |

Also no, until an open license names them: the docs websites (links are fine), `luau-lang/rfcs`, docs pages with their own license, images and other file types, and a bulk class listing read out of Studio.

**The exception for 3b.** Roblox says people may use these files "in your own projects", but not that they may pass them on or sell them. Unclear means no. If Rik or Tay accept that risk, we store and ship the fields with credit C. We suggest accepting: 2D has no other exact source.

### What each yes allows

- **Store:** the text and code in the folders below, on our machines. Anything committed here is public, so it counts as shipped.
- **Ship:** our own short summaries plus links, and short code samples, except from row 11. Row 14 ships whole and needs no credit.

| # | Repository and folder | Last change | Credit |
|---|---|---|---|
| 1, 2 | `Roblox/creator-docs`, `content/en-us/` | 2026-12-19 | 1: A. 2: B, `2023 Roblox Corporation` |
| 3a | Same, `reference/engine/` | 2026-12-19 | A |
| 7 | `luau-lang/site`, `src/content/docs/` | 2026-12-18 | B, `2019-2026 Roblox Corporation` and `1994–2019 Lua.org, PUC-Rio.` |
| 10 | `Roblox/roblox-studio-agent-plugin`, `skills/` | 2026-11-10 | B, `2026 Roblox Corporation` |
| 11 | `nonlooped/roblox-suite`, `roblox*/` | 2026-12-11 | B, `2026 nonlooped` |
| 12 | `TabooHarmony/roblox-brain`, `skills/` | 2026-12-02 | B, `2026 TabooHarmony` |
| 13 | `RobLe3/cc-blender-skill`, `plugin/skills/`, `knowledge/` | 2026-10-12 | B, `2026 RobLe3` |

Fetch `https://codeload.github.com/<repository>/tar.gz/refs/heads/main` (`master` for row 7). Dates (UTC) are for the files we take in rows 1 to 3a, and for the branch elsewhere.

- **A**, on each record: `Based on "<title>" (<link>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox.`
- **B**, in a notices file we ship: the link, `Copyright (c)` and the words above, and the full MIT text. Row 7 adds `Luau is a trademark of Roblox Corporation.`
- **C**, on each record: `API data from Roblox's engine reference (<link>). Changed by BetterStudio. Not endorsed by Roblox.`

## What 2D can answer with only the yeses

How-to questions, what a class or member is called and does, Luau itself, and what we measured. The gaps:

- **Without 3b, no exact signatures, security or inheritance.** With it, all three.
- **Deprecation needs both the tag (3b) and the message (3a).** Either can be missing.
- **Security alone misleads.** Show `capabilities` beside it.
- **Missing isn't proof of absence.** Say "not in Roblox's reference", never "doesn't exist".
- **One Studio build per snapshot,** no dates for members, no class property defaults.

## What we didn't choose, and what it costs

We rejected using the API list just because it is common to. Rows 1 to 3a, 7 and 10 rely on Roblox's open licenses holding beside its stricter Terms. We judge that they do, but Roblox doesn't say so outright.
