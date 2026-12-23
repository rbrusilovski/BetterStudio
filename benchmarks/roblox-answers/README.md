# roblox-answers

Scores a model's answers to Roblox questions, with and without BetterStudio's lookup (roadmap 2D, spec §16.2). It was built before the search, so the search can't be tuned to it.

`practice/` holds 14 public practice questions. They only show that the scoring works, so they never get a pass or a fail. **The scored questions and their answers never go in this repository, before or after a run** ([decision 0016](../../docs/decisions/0016-outside-sources.md)).

## Run it

It uses Claude Code (`claude`), signed in on your computer. Keep the question set and the run folder outside every Git repository; it refuses anything else, except a practice set.

```sh
alias score='cargo run -q -p betterstudio-roblox-answers --'

score check ~/private/questions.json                  # is the format right? asks no model
score try-marker benchmarks/roblox-answers/practice/questions.json \
                 benchmarks/roblox-answers/practice/known-answers.json   # is the marker any good?
score ask ~/private/questions.json --out ~/private/run-1 \
      --lookup lookup.json --lookup-tool mcp__betterstudio__knowledge
score mark ~/private/run-1
score report ~/private/run-1                          # --json for JSON
```

- `lookup.json` is a Claude Code MCP configuration naming one server: the lookup. `--lookup-tool` names the tools the model may use, so nothing else that server offers is allowed. (The names above are examples: the lookup doesn't exist yet.) Without `--lookup`, only the side without it is asked.
- `ask` asks each question three times on each side: 600 answers for 100 questions. `--model` (`claude-opus-5-6`) and `--effort` (`high`) are the same for both sides and for the marker.
- Stopped halfway? Run the same command again. It asks only what is missing. A question set, model, effort, lookup or rule that has changed is refused.
- `--max-usd` (100) stops new calls once the folder has cost that much, by Claude Code's own count. `try-marker` has its own (5), and prints its cost. Calls already going finish, and a call cut off after 10 minutes counts as $0.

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
- `ask`: exactly what the model gets. No two may be the same.
- `must_say`: true statements. **All** are needed, so list only what a right answer can't leave out, one fact each.
- `must_not_say`: optional, for any kind. False statements; making **one** is wrong. Use it for the likely mistake.
- Write both as full statements that make sense alone ("The method is GetTagged."), since the marker judges each one by itself.
- `sources`: `https` links to pages in a source 0016 accepts, or in this repository for our own findings. GitHub links at any commit, `create.roblox.com/docs` and `luau.org` links to the same page count as the same.
- `practice`: `false` for a private set.

## How an answer is marked

The model gives a status (`answered`, `not_in_reference` or `dont_know`), a text and its sources. Then:

1. **The status, by the program.** The wrong one for that kind is a wrong answer. "Don't know" is only right for `no_answer`.
2. **The text, by a marker.** A fresh call, for each answer, says which of the statements the text makes, and quotes where. The program checks that the quote is there and decides. For `made_up` it adds one false statement, that the API can be used as asked. For `no_answer` it adds that there is an answer or a likely guess. After three replies that can't be used, the answer stays unmarked, and there is no verdict.
3. **The sources, by the program.** "Source given" means at least one link to a page in an accepted source. A "don't know" claims nothing, so it needs none. Whether it is the *right* page is counted too, but isn't in the pass mark.

**The marker isn't told which side an answer came from.** It gets the question, the text and the statements, and nothing else. Links, commits, full Studio build numbers, tool names and BetterStudio's name are covered in the text first, unless the question uses them.

## Pass mark

Set by Rik on 2026-12-22, before any scored run. **Each** of the three runs with the lookup needs:

- at least 90 of 100 right
- all 20 made-up or misplaced APIs caught
- a source every time (we take this to leave out "don't know", which claims nothing; for Rik to confirm)
- "don't know" on at least 9 of the 10 questions with no answer

`report` prints these four numbers for every run on both sides, what else it counted, the IDs of wrong answers, and `PASS`, `FAIL` or `NOT JUDGED` with the reason. It judges only a private set with exactly the split above, three runs, and every answer marked. It quotes no question or answer.

## What it can't tell

- A false statement nobody listed in `must_not_say` goes unnoticed.
- A style of writing could still hint at the lookup.
- The marker is a model and can be wrong. Try it on the known answers first, and read some of its marks: the run folder has each one, with the marker's quotes.
- Files in a run folder can be edited by hand, and a whole run can be thrown away. Report every run folder.
