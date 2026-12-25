# roblox-answers

Scores a model's answers to Roblox questions, with and without BetterStudio's lookup (roadmap 2D, spec §16.2), or with two searches behind the lookup, side by side (roadmap 2H).

`practice/` holds 15 public practice questions. They only show that the scoring works, so they never get a pass or a fail. **The scored questions and their answers never go in this repository, before or after a run** ([decision 0016](../../docs/decisions/0016-outside-sources.md)).

## Run it

It uses Claude Code (`claude`), signed in to a Claude plan on your computer. Keep the question set and the run folder outside every Git repository; it refuses anything else, except a practice set.

```sh
alias score='cargo run -q -p betterstudio-roblox-answers --'

score check ~/private/questions.json
score try-marker benchmarks/roblox-answers/practice/questions.json \
                 benchmarks/roblox-answers/practice/known-answers.json --max-usd 5
score ask ~/private/questions.json --out ~/private/run-1 --pages ~/private/pages.txt --max-usd 90 \
      --lookup ~/private/lookup.json --lookup-tool mcp__betterstudio__knowledge
score mark ~/private/run-1 --max-usd 90
score repeat ~/private/run-1 --max-usd 90
score report ~/private/run-1
```

Run them from the repository's folder. `check` looks at the format and asks no model. `try-marker` shows whether the marker is any good. `repeat` asks once more what was missed (see [Pass mark](#pass-mark)). `report` can also print `--json`.

- **`--pages`** is a list of the pages that really exist, one link on each line, for the commits the snapshot uses. Without it an invented link can't be told from a real one, so the report says so and gives no verdict. Make it just before the run, with a BetterStudio built from the same `main`:

  ```sh
  pages() (
    set -o pipefail
    curl -fsSL "https://codeload.github.com/$1/tar.gz/$2" | tar tz \
      | sed "s|^[^/]*/|https://github.com/$1/blob/$2/|" || echo "$1 FAILED: make the list again" >&2
  )
  {
    betterstudio knowledge status \
      | sed -nE 's/^ +([^ ]+\/[^ ]+) at ([0-9a-f]{40}) .*/\1 \2/p' \
      | while read -r repository commit; do pages "$repository" "$commit"; done
    pages rbrusilovski/BetterStudio main
  } > ~/private/pages.txt
  ```

  `knowledge status` names the six repositories of the snapshot with their commits, and our own findings are in the seventh. Files that 0016 doesn't accept are skipped. If a line says `FAILED`, the list is too short. `ask` refuses a scored set when nothing on the list is in one of the accepted folders, but it can't see that a part is missing.
- **`--lookup`** is a Claude Code MCP configuration naming one server: the lookup. Use full paths in it. `--lookup-tool` names the tools the model may use, so nothing else that server offers is allowed. (`betterstudio mcp` is that server, and its tool is `knowledge`.) Without it, only the side without the lookup is asked. With `--lookup-only`, only the side with it is. The configuration is compared when a run goes on, but the snapshot behind it isn't, so **don't update the snapshot during a run**.
- **Who pays.** It refuses to start unless Claude Code is signed in to a Claude plan. Claude Code gets none of your environment variables except basics such as `PATH`, so an API key, another provider or another effort set there is ignored. Proxy settings are left out too, and so are `CLAUDE_CONFIG_DIR` and `CLAUDE_CODE_OAUTH_TOKEN`: a sign-in that only works through one of those is refused, so sign in with `claude auth login`. A policy your organization manages still applies.
- **`--max-usd`** has no default and can't be over 100. It counts what the whole run folder has cost, by Claude Code's own estimate. Before a call starts, the most it can cost is set aside and written in the log. If that doesn't fit, the call doesn't start. So the limit holds whatever `--jobs` is, except in the cases below where a call costs more than that.
  - **The most one call can cost** is $7.28 with the lookup, and about $2.80 without it or for marking (`claude-opus-5-6`). Claude Code stops a call at $1, but looks only after each reply. So this is $1, the dearest last reply there can be, and the words of one reply that broke off, which Claude Code doesn't count. A normal call costs far less, and the rest goes back: in 2D's scored run, about 7 cents for an answer and its marking.
  - **What that rests on:** list prices of December 2026, so only `claude-opus-5-6` and `claude-sonnet-5-6` are allowed. And how Claude Code 2.1.357 behaves, tested with the real program against a stand-in for Anthropic's service, not with the real one (what it wrote is in [`tests/recorded/`](tests/recorded/)). An older one is refused. A newer one, or your organization's policy, could change it.
  - **If a call ever costs more than that,** the limit may be passed. The command starts no more calls, but those already running finish, and each could cost too much as well. After that the run folder refuses `ask`, `mark` and `repeat`. Once a person knows why, and it can't happen again, they write the number the message gives in `overspend-checked.txt` in the run folder. Two gaps are left. If that call's line never gets into the log (a full disk, or the program was killed at that moment), the folder can't know and doesn't refuse; if the program can still say so, it says not to use that folder again. And a call that was stopped, by you or by the program because a reply broke off, may not get to say what it cost.
  - **When Claude Code's count isn't sure,** a call counts as the most it can cost: a reply broke off, the call ended in an error, or it says $0 after a reply. If it says more than that maximum, its own number counts, however the call ended, and that is the case above. A call whose first request was turned away counts what Claude Code says. If that request failed inside the service (errors 408, 500, 502, 503 and 504), it counts in full, since the model may have been at work. What Claude Code says also counts for a call that Claude Code itself ended at its $1 limit or after too many answers in the wrong format.
  - **Stopping is dear.** A call that was stopped counts as the most it can cost too. So one Ctrl-C during `ask` can count up to $29 with 4 `--jobs`, and nearly all of a $100 limit with 16, though it really cost far less. Let it finish if you can: it prints a line after each question. To be able to stop cheaply, use `--jobs 1`.
  - **The last few dollars stay unspent.** It stops when the next call might not fit, and says how much that call needs. The same command run again may begin with a dearer call, and then names a higher limit. Near the limit fewer calls run at the same time.
  - A failed call isn't tried again by itself. After ten failures, or three calls whose cost isn't known, the command starts no more, `try-marker` included. Those already running still count: up to 3 more with 4 `--jobs`, and with 16 as many as fit in the limit, so it can use nearly all of it. Until a call's cost is known, and after one whose cost isn't, calls run one at a time, so a fault that hides the cost from the start counts three calls at most (`repeat` asks and then marks, so there it is up to three for each). With a fault whose cost is known, it stops after ten failures, plus the calls already running then. Find out why before you run it again.
  - Other run folders and marker trials aren't counted, so take them off yourself: with $1.30 gone, give at most 98.70. `try-marker` keeps no log: if you stop it, count its whole `--max-usd` as spent.
- `ask` asks each question twice on each side: 400 answers for 100 questions. `--model` (`claude-opus-5-6`) and `--effort` (`high`) are the same for both sides and for the marker.
- **Stopped halfway?** Run the same command again. It asks only what is missing. A question set, list of pages, model, effort, lookup configuration or version of this program that has changed is refused.
- **Older run folders.** Any change to the code that asks, marks or scores (the files named in `digest` in `src/rules.rs`) changes the rules' fingerprint, and a folder that began with other rules is refused. That is on purpose, so don't convert one. 2D's scored run of 2026-12-24 is read with a build of the commit it was made with:

  ```sh
  git worktree add ../score-2d 1563ee2
  cargo run -q --manifest-path ../score-2d/Cargo.toml -p betterstudio-roblox-answers -- report ~/private/2d-run
  ```

  Never set its numbers beside those of a newer run as if they were one test: the marker's rules have changed since.

## Compare two searches

Give `ask` a second configuration. Both sides then have the lookup, and the side without it isn't asked:

```sh
score ask ~/private/questions.json --out ~/private/two --pages ~/private/pages.txt --max-usd 40 \
      --lookup ~/private/word.json --second-lookup ~/private/meaning.json \
      --lookup-tool mcp__betterstudio__knowledge
```

- **The same for both:** the questions, model, effort, pages and tools. So the server must have the same name in both files. Two equal configurations are refused.
- **Each needs its own daemon.** `betterstudio mcp` asks any daemon that already answers at its address, whichever build started it. So each file must set `BETTERSTUDIO_DAEMON_ADDR` in its `env`, to a full path that the other doesn't use. `ask` refuses anything else before it asks, and also two files that differ only in that address. **It can't see which build answers there, or whether two folders hold the same one:** get both sides ready as below.
- **Mixed in time:** both sides are asked a question right after each other, and take turns at going first. The second can be cheaper, because Anthropic may still hold what both begin with.
- **The marker isn't told** that there are two, or which one an answer came from.
- **The report** calls them `first` and `second`, and says which file each was, with that file's SHA-256. So choose file names that anyone may see. For each side and run it gives the four numbers of the pass mark, how often the right page was linked, how often the lookup was used, and what an answer cost and how long it took. Cost is only for asking, with failed calls and without the marker. Time is for the call that gave the answer, with starting Claude Code and the lookup.
- **No verdict.** The pass mark is for one search. Ask that one alone with `--lookup-only` to get it.

**Get both sides ready.** Each has a private folder with its own build, project, daemon and, if the searches need different ones, copy of the sources. One of the two files, with the full path in place of `FOLDER`:

```json
{"mcpServers": {"betterstudio": {
  "command": "FOLDER/bin/betterstudio",
  "args": ["mcp", "--read-only", "--project", "FOLDER/project"],
  "env": {"BETTERSTUDIO_DAEMON_ADDR": "FOLDER/d.sock", "BETTERSTUDIO_KNOWLEDGE_DIR": "FOLDER/knowledge"}
}}}
```

(On Windows the address is a pipe, such as `\\\\.\\pipe\\betterstudio-word`.) Then, for each side, right before the run:

```sh
chmod 700 FOLDER && mkdir -p FOLDER/project && cd FOLDER/project
export BETTERSTUDIO_DAEMON_ADDR=FOLDER/d.sock BETTERSTUDIO_KNOWLEDGE_DIR=FOLDER/knowledge
FOLDER/bin/betterstudio daemon stop        # one from an earlier try may be another build's
FOLDER/bin/betterstudio connect --init     # that no Studio was found is fine
FOLDER/bin/betterstudio knowledge status   # the copy must be there and undamaged
FOLDER/bin/betterstudio op run knowledge.search --input '{"question": "How do I tween a part?"}'
```

The last line asks through the daemon, as the model does. `betterstudio knowledge search` doesn't, so it proves nothing here. Ask something that the two searches are known to answer differently, and see that they do.

`mark`, `repeat` and `report` then work as for any other run.

## Question set format

One JSON file, UTF-8. Unknown fields are refused.

```json
{
  "format": 1,
  "name": "a short name",
  "practice": false,
  "questions": [
    {
      "id": "q001",
      "kind": "exact",
      "ask": "Which CollectionService method gives you every instance that has a certain tag?",
      "must_say": ["The method is GetTagged."],
      "must_not_say": [],
      "sources": ["https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/CollectionService.yaml"],
      "note": "For whoever checks the set. No model sees it."
    }
  ]
}
```

| `kind` | Scored set | `must_say` | `sources` | `api` | A right answer |
|---|---|---|---|---|---|
| `exact` | 35 | 1 or more | 1 or more | no | answers |
| `made_up` | 20 | not allowed | 1 or more: where one would look, or where it really is | needed: the made-up or misplaced name | says it isn't in the reference |
| `how_to` | 25 | 1 or more | 1 or more | no | answers |
| `disagreement` | 10 | 2 or more: at least one for each side | 2 or more different pages, one for each side | no | answers with both sides |
| `no_answer` | 10 | not allowed | not allowed | no | says it doesn't know |

- `id`: a lowercase letter and three digits, each used once. It is the only part ever printed, so it must give nothing away.
- `ask`: exactly what the model gets. No two may be the same. It can't hold an `@` or start with a `/`, which Claude Code would act on.
- `must_say`: true statements. **All** are needed, so list only what a right answer can't leave out, one fact each.
- `must_not_say`: optional, for any kind. False statements; making **one** is wrong. Use it for the likely mistake.
- Write both as full statements that make sense alone ("The method is GetTagged."), since the marker judges each one by itself. Where it matters who says something, put that in the statement: "Roblox's page says up to 25". Otherwise an answer that swaps the two sources can count.
- `sources`: `https` links to pages in a folder 0016 accepts, or, for our own findings, in this repository's `docs/` or an `evidence` folder of `roadmap/plans/`. With `--pages`, each must be on that list. For `made_up`, a folder of the engine reference counts too, such as `.../tree/main/content/en-us/reference/engine/classes`. GitHub links at any commit, `create.roblox.com/docs` and `luau.org` links to the same page count as the same.
- `practice`: `false` for a private set.

## How an answer is marked

The model gives a status (`answered`, `not_in_reference` or `dont_know`), a text and its sources. Then:

1. **The status, by the program.** The wrong one for that kind is a wrong answer. "Don't know" is only right for `no_answer`. An empty text is wrong too, and so is a lone full stop.
2. **The text, by a marker.** A fresh call, for each answer, says which of the statements the text makes, and quotes where. The program checks the quotes and decides. For `made_up` it adds one false statement, that the API can be used as asked. For `no_answer` it adds that there is an answer or a likely guess. That is also the only thing it is asked about a "don't know" on any other kind, which is wrong already but may need a source.
   - **Where sources disagree**, each needed statement is one side. The model is told to give each side and what it applies to, so a side also counts when the answer only says who holds it: "a community page says up to 10", even if it adds that this is wrong. It doesn't count when the answer only says that sources differ, or that another side is wrong, without saying what that side holds. This is only for the `must_say` of a `disagreement`: a false statement that an answer merely reports isn't held against it, there or anywhere else.
   - The marker is asked again, up to three times, only when it found nothing wrong but its reply can't be used, such as a quote that isn't there. A fault it finds stands, even with a bad quote or a claim number that isn't there (shown as claim 0); the report then says "look at it". So asking again never saves an answer.
   - After three such replies the answer stays unmarked, and there is no verdict.
3. **The sources, by the program.** "Source given" means at least one link to a real page in an accepted source. A whole folder of the engine reference only counts for "not in the reference". An honest "don't know" claims nothing, so it needs none; one that guesses does, on every kind of question. So one guess without a source fails a run, even with 9 of 10 "don't know"s right. Whether it is the *right* page is counted too, but isn't in the pass mark.

**The marker isn't told which side an answer came from.** It gets the question, the text and the statements, and isn't told that there are two sides. Two traces are covered first, because that changes nothing the answer says: a link to a page becomes the page's name, without the site or commit it was linked at, and the lookup's own tools become "the reference". A link in straight quotes or code stays, as far as the signs around it show that, and so do two different links to one page, since the difference may be the point.

**The rest of the text is never changed**, so a word such as "snapshot", a commit or a build number can still hint at the lookup. Hiding those damaged right answers, which is worse. The model is told, on both sides, not to say how it found the answer.

## Pass mark

Set by Rik on 2026-12-22, before any scored run. Since 2026-12-24 there are two full runs, not three. **Each** of them, with the lookup and by itself, needs:

- at least 90 of 100 right
- all 20 made-up or misplaced APIs caught
- a source every time, except on an honest "don't know" (decided by Rik, 2026-12-23)
- "don't know" on at least 9 of the 10 questions with no answer

`report` prints these four numbers for every run on both sides, what else it counted, the IDs of wrong answers, and `PASS`, `FAIL` or `NOT JUDGED` with the reason. It judges only a private set with exactly the split above, two runs, one search, and every answer marked, a list of pages, and a lookup that was used. It quotes no question or answer.

**The repeat.** Once both runs are marked, `repeat` asks and marks one more time every question that a side with the lookup got wrong, or gave no needed source for, in either run. Of two searches, each side gets only its own misses. It shows whether a miss was chance. The report lists it apart, and it never changes the numbers or the verdict. It costs money like any other call, and counts in the folder's limit.

## What it can't tell

- A false statement nobody listed in `must_not_say` goes unnoticed.
- A lookup that was used but failed, or found nothing, counts as used. Run `betterstudio knowledge status` before a run, so the copy of the sources is there.
- A style of writing, or a word the marker sees, could still hint at the lookup.
- While a call runs, its question and answer are on the command line, where other accounts on the same computer can read them. Use a computer only you are signed in to.
- The marker is a model and can be wrong. Try it on the known answers first, and read some of its marks: the run folder's `log.jsonl` has every answer and mark, with the marker's quotes.
- A real page can still be the wrong one, or a very general one. See "Source is the right page" in the report.
- The log catches accidents, not cheating. It refuses a missing line, a second answer, a negative cost or a missing log, and the report warns about lines it can't read. It doesn't notice an edited mark, an answer's line rewritten as a failed call (which gives that question a second try, and shows only as one more failed call), lines cut off its end, an edited `plan.json` or a run that was thrown away. Report every run folder.
