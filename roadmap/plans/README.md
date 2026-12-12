# Execution plans

A plan says how a group of roadmap subphases gets done: the order, who or what runs each step, how each step is tested, and where a person has to step in. The roadmap says *what* and *in which order*; a plan says *how*.

## Layout

One folder per plan, named after the phase and the work it covers:

```text
plans/
  <phase>-<short-name>/
    PLAN.md        manifest: goal, stage table, status board, conventions
    stage1.md      one file per stage, each with its phases and tests
    stage2.md
    ...
    BOSS.md        optional: instructions for a boss session that runs the plan with worker agents
    briefs/        optional: one brief per worker agent
```

File names are fixed: `PLAN.md`, `stage1.md`, `stage2.md` (no zero-padding, no titles). Phases are numbered `Phase 1.1`, `Phase 1.2`, where the first number is the stage. Stage numbers are never reused; a removed stage leaves a line in the plan's revision log.

## Status

- The [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) is the only place that says whether a **roadmap ID** is in progress, waiting for review or complete.
- The checkboxes in a plan are an **execution log** for the steps inside those IDs, so a fresh session can see what has run and what it proved. They never mark a roadmap ID done.
- Plan checkboxes are only changed by whoever runs the plan, and land in the repo through a pull request like any other change.

## Current plans

| Plan | Roadmap IDs | Owner |
|---|---|---|
| [phase-0-survey-and-studio-bridge](phase-0-survey-and-studio-bridge/PLAN.md) | 0.1, 0.2, 0.3 | Rik |
