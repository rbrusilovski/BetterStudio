# 2C · The words behind each source

Evidence for [decision 0016](../decisions/0016-outside-sources.md). Numbers match its rows. Only the deciding words are quoted; nothing else was taken.

How it was read, on 2026-12-23 (UTC), by Rik's agent:

- **Live** means the file or page itself was fetched that day.
- **Copy** means a saved copy. We used one for two Roblox pages: its Terms of Use, and its Name and Logo Guidelines (copy of 2026-12-20). The live Terms page answers programs with a browser check, which we did not try to get past. The Terms copy is from **2026-12-22** and says it took effect on 2026-11-01. A page-reading tool gave us the excerpts, some joined from pieces, so **open the link in a browser and check those quotes** before accepting. "…" marks where we cut a sentence.

## Roblox's Terms of Use (every row that uses Roblox's content: 1 to 10, and the websites)

[Terms of Use](https://en.help.roblox.com/hc/en-us/articles/115004647846-Roblox-Terms-of-Use), copy of 2026-12-22. `devforum.roblox.com/tos` and the "Terms" link on `create.roblox.com` both lead to this page.

What they cover, User Terms section 1:

> applications, forums, content, functionality, products, and services (together with the Platform, "Services")

What they forbid, section 9.2, items 1, 4, 5 and 8:

> access, reproduce, download, distribute, display, publicly perform, sell, license, alter, modify or otherwise use any part of the Service (including the source code of any proprietary software used to deliver the Service) or any Content except: … as expressly authorized by the Service; or … with prior written permission from Roblox and, if applicable, the respective rights holders;

> access the Services using any means (for example, through data mining, robots, crawlers, scrapers or other automated data gathering and extraction tools) in connection with the training, development, or use of machine learning models or AI;

> harvest any Content or data on the Services for any purpose including in connection with the training, development, or use of machine learning models or AI;

> use Roblox-Owned Content outside the Services or in connection with any off-Services merchandise, film, publication, or other derivative work.

Roblox's own content, section 3.4.1:

> Roblox-Owned Content may not be used outside of the Services unless such use is both (a) expressly authorized by Roblox and (b) consistent with Roblox's Name and Logo Guidelines.

APIs and Documentation, Creator Terms section 4.3:

> … limited, non-exclusive, non-sublicensable, non-transferable, non-assignable, revocable license to access and use the Roblox APIs and Documentation we make available to you solely as necessary to access the Services to the extent permitted under these Creator Terms.

> … you may not access or use the APIs or Documentation except as set forth in these Creator Terms.

"Documentation" means "any applicable documentation Roblox makes available for use with Roblox Creator Platform", "including the documentation on Creator Hub".

Open source software, User Terms section 9.5:

> Some of the Services include software subject to separate open source license terms, and your use of those Services is subject to your compliance with those license terms, when applicable.

> Open source software licenses constitute separate agreements with you so we encourage you to review them. To the limited extent the open source software license expressly supersedes these User Terms, the open source license instead sets forth your agreement with Roblox solely for the applicable open source software.

Creator Terms section 4.4 says the same of software "required by or included in Roblox APIs", with "expressly supersedes these Creator Terms".

Users' own posts, User Terms section 3.1:

> You retain all ownership, right, title, and interest in and to your Content as permitted by law, …

## 1 and 2. Creator docs

[README, "Licenses"](https://github.com/Roblox/creator-docs/blob/main/README.md#licenses), live:

> For prose, this project uses the Creative Commons Attribution 4.0 International Public License.

> Code samples are available under the MIT License.

[LICENSE](https://github.com/Roblox/creator-docs/blob/main/LICENSE), sections 2(a)(1), 2(a)(5)(b) and 2(b)(2), live. Selling is allowed; locks and extra terms are not:

> reproduce and Share the Licensed Material, in whole or in part; and

> You may not offer or impose any additional or different terms or conditions on, or apply any Effective Technological Measures to, the Licensed Material if doing so restricts exercise of the Licensed Rights by any recipient

> Patent and trademark rights are not licensed under this Public License.

[LICENSE-CODE](https://github.com/Roblox/creator-docs/blob/main/LICENSE-CODE), live:

> Copyright (c) 2023 Roblox Corporation

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files

- **GitHub's label** shows both licenses, which matches the files.
- **Other file types:** the README names a license for prose and for code samples only. So images, video, audio, models, zips and the JSON files (the Open Cloud reference among them) are a no.
- **Pages with other terms**, found by searching every `.md` file on 2026-12-23. Skip these:
  - The [battle-royale](https://github.com/Roblox/creator-docs/blob/main/content/en-us/resources/battle-royale/index.md) folder, [npc-kit](https://github.com/Roblox/creator-docs/blob/main/content/en-us/resources/npc-kit.md) and [weapons-kit](https://github.com/Roblox/creator-docs/blob/main/content/en-us/resources/weapons-kit.md). Each notice says, live:

    > The content of this project and documentation can be used under Roblox's

    then links the [Limited Use License](https://github.com/Roblox/creator-docs/blob/main/content/en-us/resources/limited-use-license.md), which is "non-transferable, non-sublicensable, revocable" and only for use on Roblox. The battle-royale notice is on the index but covers the project, so it also covers `building-system`, `core-scripts`, `installation-and-setup`, `minimap-system`, `pickup-system`, `run-the-game` and `the-storm`.
  - The `education/` folder. Its [FAQ](https://github.com/Roblox/creator-docs/blob/main/content/en-us/education/resources/frequently-asked-questions-education.md) says the curriculum is under "a Creative Commons license to be used and adapted for the classroom" without naming which one.
  - Not skipped: `tutorials/`, though `education/` links to it as curriculum. No page there names a license of its own, so the repository's applies.
  - The license pages themselves: `resources/limited-use-license.md` and `resources/builder-font-license.md`.

### Do GitHub's licenses hold beside Roblox's Terms?

This decides rows 1, 2 and 3a, and also 7 and 10, which are Roblox's too.

**Why these rows are a yes.** Roblox itself published an open license on these files. The licenses allow copying, changing and selling. Two of the Terms' bans have an exception for permission: 9.2 item 1 for "prior written permission from Roblox", and 3.4.1 for use "expressly authorized by Roblox". We read a license that Roblox wrote into its own repository as that permission. This is our reading. Roblox doesn't say it.

**What counts against us:**

- **The Terms may cover the GitHub copy.** Their definition of Documentation isn't limited to the website, and 4.3 allows using Documentation only "as set forth in these Creator Terms".
- **Section 9.2 item 8 bans use outside Roblox's services and, as we read it, has no exception.** If it applies here, it conflicts with the open licenses.
- **Sections 9.5 and 4.4 don't rescue us.** They let an open source license win only where it "expressly supersedes" the Terms, and only for software. Neither CC BY 4.0 nor MIT mentions Roblox's Terms.
- **Section 3.4.1 also asks that use fits the [Name and Logo Guidelines](https://en.help.roblox.com/hc/articles/115001708126).** Under "DON'Ts" they list:

  > Use the Roblox name, logos, badge, or “Classic Roblox Avatars” in commercial uses including physical products

  > Imply official Roblox partnership or endorsement.

  We take no logos, and the credits say "Not endorsed by Roblox". But the credits must name Roblox, even in our own tool. How the product itself may use the name is a separate question this record doesn't answer.
- **Anyone with a Roblox account has agreed to the Terms,** so Roblox could hold that person to them.

**If Roblox's Terms outweigh its licenses,** these five yeses fail, and we would have to remove that content.

**Prose (rows 1 and 3a) is the weakest,** because 9.5 and 4.4 speak only of software. In its favor, CC BY 4.0 is "irrevocable" and says, in sections 2(a)(5)(a) and 7(b):

> Every recipient of the Licensed Material automatically receives an offer from the Licensor to exercise the Licensed Rights under the terms and conditions of this Public License.

> Any arrangements, understandings, or agreements regarding the Licensed Material not stated herein are separate from and independent of the terms and conditions of this Public License.

**MIT material (rows 2, 7 and 10) is stronger.** Section 9.5 calls open source software licenses "separate agreements", and MIT names the rights to:

> use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software

A written line from Roblox, saying the repository's licenses apply whatever the Terms say, would settle all of this.

**Rik's decision, 2026-12-23.** "Let's just assume that the open license wins over Roblox terms moving forward". He wrote it when accepting the written docs (1 and 3a). We read it as accepting rows 2, 7 and 10 too, because this is the only doubt on them. It is an assumption, not a finding: everything above still stands as the risk.

**No sale, but a public repository.** On 2026-12-23 Rik said: "Better Studios isn't going to be sold. It's just going to be an internal dev tool for me and my team." The rows were judged as if it might be sold, and were not judged again. Most of the risk left is in publishing, because this repository is public:

| Rows | Full copy and anything built from it | In the public repository |
|---|---|---|
| 1, 2, 3a, 7, 10, 12, 13 | Team's machines only | Our summaries, links and short code samples, credited |
| 3b | Team's machines only | Nothing. It is the weakest yes, and Roblox's words cover "your own projects" |
| 11 | Team's machines only | Our summaries and links, credited. No code |
| 14 | Already here and in the evidence store | All of it |

Rik accepted publishing 3b too. Keeping it off the repository is our plan, because nothing needs it there.

### The website

[create.roblox.com/docs](https://create.roblox.com/docs), live: its footer has a Roblox copyright line and a link to the Terms above, and we found no open license there. Its `robots.txt` doesn't block the docs, and its [llms.txt](https://create.roblox.com/docs/llms.txt) guides AI agents. Neither says anything about storing or shipping.

## 3. Engine API reference

[README, "Document Types"](https://github.com/Roblox/creator-docs/blob/main/README.md#document-types), live, about the `.yaml` files in `content/en-us/reference`:

> We provide these files so that you can view the source and use them in your own projects, but we **no longer** accept pull requests on the reference `.yaml` files.

[The engine folder's own README](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/README.md), live:

> We provide the generated YAML files in these directories so that you can view the source or use them in your own projects.

- **3a, the written text** (`summary`, `description`, `deprecation_message`) is prose, so CC BY 4.0 covers it. We also keep the names of classes, members, enums and their items, datatypes, libraries and globals. The prose uses those names itself, and a summary has to say what it is about. Parameter names belong to 3b.
- **3b, every other field**, `inherits` included, is neither prose nor code samples, so neither license clearly names it. That is also why credit C names no license. The starting point is a ban: the Terms above bar use outside Roblox's services unless Roblox expressly authorized it. The only permission we found is the two sentences above. They allow use in our own projects, and don't mention passing the files on or selling them. That may not be enough, so we suggested a no until Roblox answers. In favor of a yes, the repository's `LICENSE` file makes no exception for these files. **On 2026-12-23 Rik chose to accept the risk**, so it is a yes. The doubt above still stands.

What the files hold, checked across all 1,233 on 2026-12-23:

- Class members have a type or return type, `tags`, `deprecation_message`, `security` and `capabilities`, and all but events have `thread_safety`. Datatype and library functions have no security field.
- Deprecation is spread over two fields. 432 entries have the `Deprecated` tag and a message. 210 have the tag only, and 111 of those say "deprecat…" in their text. 176 have a message only, and 59 of those just say "functionally equivalent" to another member. So 2D must check both fields.
- No class property has a default value. A few datatype properties do.
- No `.yaml` file has a Studio build. [`STUDIO_VERSION`](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/STUDIO_VERSION) in the same folder does: `0.751.0.7511598` that day. It is one build for the whole folder. It isn't prose or code either, but a version number is a fact we can state.
- `code_samples` lists IDs only, and the one we looked up isn't in the repository. 85 files have Luau code inside their descriptions, which row 2 covers.
- [`Script.yaml`](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Script.yaml) shows `Source` with security `None` and capability `PluginOrOpenCloud`.

## 4. Roblox's own API list

`https://setup.rbxcdn.com/<version>-API-Dump.json`, live headers only. No open license comes with it. Some replies carried this header, which settles it:

> x-terms-message: Terms apply https://help.roblox.com/hc/articles/115004647846-Roblox-Terms-of-Use?ref=api.

Studio can also write the file out, under the same Terms.

## 5. Copies of the API list

- **[MaximumADHD/Roblox-Client-Tracker](https://github.com/MaximumADHD/Roblox-Client-Tracker/blob/roblox/README.md)**, live. No license file at the usual names, no GitHub label, and no license in the README, which says:

  > Any storage of assets and code owned by Roblox in this repository are mirrors of content derived from Roblox Studio for the purposes of diffing.
- **[rojo-rbx/rbx-dom](https://github.com/rojo-rbx/rbx-dom/blob/master/LICENSE.txt)**, live. MIT, "Copyright (c) 2018-2025 The Rojo Developers". That covers their code, not Roblox's data. [How the database is made](https://github.com/rojo-rbx/rbx-dom/blob/master/rbx_reflector/README.md):

  > Generate API dump via `RobloxStudioBeta -FullAPI <output>`

  The code is still fine under 0002, but [`rbx_binary`](https://github.com/rojo-rbx/rbx-dom/blob/master/rbx_binary/Cargo.toml) depends on `rbx_reflection_database`, which carries the data.
- **[JohnnyMorganz/luau-lsp](https://github.com/JohnnyMorganz/luau-lsp/blob/main/LICENSE.md)**, live. MIT, "Copyright (c) 2022 JohnnyMorganz". Its Roblox types come from the tracker above, per [its script](https://github.com/JohnnyMorganz/luau-lsp/blob/main/scripts/dumpRobloxTypes.py):

  > API_DUMP_URL = "https://raw.githubusercontent.com/MaximumADHD/Roblox-Client-Tracker/roblox/Full-API-Dump.json"

## 6. Release notes

They are on the [website](https://create.roblox.com/docs/release-notes/release-notes-730) (live, no license on the page) but not in the open repository, whose [link checker](https://github.com/Roblox/creator-docs/blob/main/tools/checks/utils/links.ts) says, live:

> const closedSourceDirectories = ['content/en-us/release-notes/'];

Weekly posts on the forum fall under row 8.

## 7. Luau

[README](https://github.com/luau-lang/site/blob/master/README.md), live:

> This repository hosts the official Luau website, accessible on https://luau.org, including all the user-facing language documentation therein.

[LICENSE.md](https://github.com/luau-lang/site/blob/master/LICENSE.md), live. MIT, which covers "associated documentation files":

> Copyright (c) 2019-2026 Roblox Corporation

> Copyright (c) 1994–2019 Lua.org, PUC-Rio.

[Brand page](https://github.com/luau-lang/site/blob/master/src/content/docs/brand.mdx), live:

> Any project that uses the Luau name should include the following attribution: “Luau is a trademark of Roblox Corporation.”

- `luau.org` itself was blocked from this machine, so its own terms weren't read. That makes the website a no; the repository is enough.
- [`luau-lang/rfcs`](https://github.com/luau-lang/rfcs): no license file at the usual names, no GitHub label, and none in its README.

## 8. Developer Forum

Two owners, and neither gives us a license. The author keeps the post (section 3.1 above), and the Terms bar harvesting forums (section 9.2). Reading a post by hand and testing its claim ourselves is row 14.

## 9. Studio's own words

Tool descriptions, built-in skill text and error text come from Roblox's software and have no open license beside them. The Terms above apply (section 3.4.1). What a tool does, in our words, is row 14. The docs pages about them are row 1.

## 10 to 13. Example and skill repositories

License files, all live. Each has the full MIT text, starting:

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files

| # | Repository | Copyright line | GitHub label |
|---|---|---|---|
| 10 | [Roblox/roblox-studio-agent-plugin](https://github.com/Roblox/roblox-studio-agent-plugin/blob/main/LICENSE) | `Copyright (c) 2026 Roblox Corporation` | MIT, matches |
| 11 | [nonlooped/roblox-suite](https://github.com/nonlooped/roblox-suite/blob/main/LICENSE) | `Copyright (c) 2026 nonlooped` | MIT, matches |
| 12 | [TabooHarmony/roblox-brain](https://github.com/TabooHarmony/roblox-brain/blob/main/LICENSE) | `Copyright (c) 2026 TabooHarmony` | MIT, matches |
| 13 | [RobLe3/cc-blender-skill](https://github.com/RobLe3/cc-blender-skill/blob/main/LICENSE) | `Copyright (c) 2026 RobLe3` | MIT, matches |

- **Folders.** Only the skill folders named in 0016 are in, and inside them any `tests/` or `evals/` folder is out.
- **Row 10** is one setup skill. Its `evals/` folder holds five Studio tool descriptions that Roblox published under MIT. Row 10 governs those five, not row 9, but they are outside the named folder, so 2D doesn't take them.
- **Row 11 mixes in Roblox's material.** [`types/`](https://github.com/nonlooped/roblox-suite/blob/main/types/README.md) is luau-lsp's Roblox type file, a no under row 5, and is outside the named folders. Its [subscriptions page](https://github.com/nonlooped/roblox-suite/blob/main/roblox-gamepasses/references/subscriptions.md) follows Roblox's own [sample](https://github.com/Roblox/creator-docs/blob/main/content/en-us/production/monetization/subscriptions.md) closely, and other pages share lines too. So we ship no code from row 11: the original is in row 2, with Roblox's credit.
- **Rows 10, 12 and 13:** we compared their Markdown and scripts with the creator docs, line by line, and found no file with three or more long lines in common. That doesn't rule out reworded text or other sources.
- Row 12 lists its sources at the top of each skill, and [`roblox-building`](https://github.com/TabooHarmony/roblox-brain/blob/main/skills/gameplay/roblox-building/SKILL.md) includes a forum post.

## 14. Our own findings

[Spec §16](../../BetterStudio_AI_Capability_Platform.md#16-source-ingestion-and-knowledge-quality) names them as a source:

> internally reproduced findings

We ran the tests and write the results, so no one else's license applies. They come from this repository and BetterStudio's evidence store. Each one carries its own date, its test and the Studio build it was seen on, and that date is how fresh it is. This excludes Studio's own text (row 9). Whether a full class listing read out of Studio, for example with `ReflectionService`, is a finding or a copy of the API list is unclear, so it is a no.

## Rules for 2D's importer

1. Take `.md`, `.mdx`, `.yaml` and code files, plus `STUDIO_VERSION`. From the engine reference, keep rows 3a and 3b, marking which fields are 3b so they can be removed if Roblox objects. Never commit the copies or the snapshot built from them.
2. Skip any page that names its own license. A notice on an `index.md` covers its whole folder. Today's pages are listed under rows 1 and 2.
3. Skip any `tests/` and `evals/` folder in rows 10 to 13.
4. In rows 10 to 13, anything taken from another source follows that source's row for storing, shipping and credit. If that source is a no, the claim is only a lead to test.
5. Before each import, compare the fingerprints below, and check that the three creator-docs README sentences quoted above are still there, word for word. If anything changed, stop and ask.
6. In credit A, the title is the page's `title`, or `name` in the engine reference. Add no terms or locks to the CC BY parts.
7. "Last change" for rows 1 and 2 is for the files we take. The folder also changed on 2026-12-22, in file types we skip.

## License fingerprints

SHA-256 of each file as fetched from `raw.githubusercontent.com` on 2026-12-23. The creator-docs README also decides rows 1 to 3b. It changes often, so use rule 5 instead of a fingerprint.

| File | SHA-256 |
|---|---|
| [Roblox/creator-docs/main/LICENSE](https://github.com/Roblox/creator-docs/blob/main/LICENSE) | `9ba9550ad48438d0836ddab3da480b3b69ffa0aac7b7878b5a0039e7ab429411` |
| [Roblox/creator-docs/main/LICENSE-CODE](https://github.com/Roblox/creator-docs/blob/main/LICENSE-CODE) | `3b9daa1ab53f97deca19fe9abc9c54cde5619f59b1ad3aa2d6954eef3f578811` |
| [luau-lang/site/master/LICENSE.md](https://github.com/luau-lang/site/blob/master/LICENSE.md) | `c7c6f287cc2594eec205aac1a5561d2a9d12c375483aff6b32f379da99544f84` |
| [Roblox/roblox-studio-agent-plugin/main/LICENSE](https://github.com/Roblox/roblox-studio-agent-plugin/blob/main/LICENSE) | `3c3b42611c5d7039d77e8a1256bcb163a5cbb434ec80b8aaba07769aa2559087` |
| [nonlooped/roblox-suite/main/LICENSE](https://github.com/nonlooped/roblox-suite/blob/main/LICENSE) | `1989f8c1227296830331eae9793a06515d236c7f745195f5ef5fcfc688386450` |
| [TabooHarmony/roblox-brain/main/LICENSE](https://github.com/TabooHarmony/roblox-brain/blob/main/LICENSE) | `741bf0a840b7c9ce7da19ad7b51a02d762c3ba82887e2da670204af10d1f9ff3` |
| [RobLe3/cc-blender-skill/main/LICENSE](https://github.com/RobLe3/cc-blender-skill/blob/main/LICENSE) | `53551803e298669de282d339c7e85ae64e6fbf370d07ca08105d8e0a2d2fbf3d` |
