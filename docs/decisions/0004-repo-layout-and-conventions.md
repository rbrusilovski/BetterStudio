# 0004. Repository layout and conventions

- **Status:** accepted
- **Date:** 2026-12-12
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 0.5
- **Supersedes:** none
- **Amended 2026-12-22 (approved by Rik):** both Phase 0 spikes are deleted, as rule 2 asks, so the workspace no longer excludes `spikes` and CI no longer checks the 0.4 spike's manifest. The edited sentences in rules 3 and 6 are marked.
- **Amendment proposed 2026-12-25 by Rik's agent (accepted only when Rik or Tay merges [PR 118](https://github.com/rbrusilovski/BetterStudio/pull/118)):** the Windows job of rule 6 is now two jobs that run side by side, because one came close to its time limit. Together they run the same checks and the same tests. The checks are named `rust 1 of 2 (windows-latest)`, `rust 2 of 2 (windows-latest)` and `rust (macos-latest)`, so where rule 9 says `rust (windows-latest)`, read the two Windows names. The limits are 30 minutes for each Windows job and 45 for macOS, not 15. The rules' own text is unchanged.

## Context

Roadmap 0.5 asks for "the §26 folder skeleton, branch rules, review between the two of you, and a basic CI check". Agreeing on the layout, together with 0.4's stack, is half of the Phase 0 exit gate.

Inputs:

- **Spec §26** lists the top-level folders and asks for one source of truth for schemas. **§20** says which language does which job, and asks for a small fixture corpus in the repo plus a larger opt-in benchmark set.
- **Decision 0003** (accepted) chose a Rust core and lists seven things 0.5 must provide ("Consequences for 0.5").
- **Rik's Phase 0 plan** used `docs/survey/` and `spikes/` as placeholders until 0.5 sets the real layout.
- **What exists today:** the spec, `AGENTS.md`, `README.md`, `roadmap/`, `docs/decisions/`, `docs/survey/`, `spikes/studio-bridge/` (Node, from 0.2), `spikes/stack-0.4/` (Rust, from 0.4), the `roadmap-ids` workflow and the PR template. No product code yet.
- **GitHub plan:** the repo is private. GitHub's documentation lists protected branches and code owners in private repositories as features of GitHub Pro, Team and Enterprise only, and the rulesets API answers this repo with "Upgrade to GitHub Pro or make this repository public to enable this feature."

## Decision

1. **The §26 folders sit at the repo root.** §26 calls the root `betterstudio/`; that is this repository.

   | Folder | What goes here (§26) | Language (0003, §20) | Now |
   |---|---|---|---|
   | `native/` | Companion design bible scope (track F) | Decided under track F | README |
   | `core/` | Local service, registry, permissions, project identity | Rust | crate `betterstudio-core` |
   | `sdk/` | CLI, MCP, client integration, schemas | Rust | crate `betterstudio-sdk`, plus `sdk/schemas/` |
   | `knowledge/` | Ingestion, normalization, indexes, source manifests | Rust (local indexes) | README |
   | `skills/` | Versioned shipped packages | Skill files; each tool in the language §20 gives its domain | README |
   | `toolkit/` | Shared executable production operations | Rust, except mature algorithms kept in their own language | README |
   | `adapters/studio/` | Supported operations and capability probing | Rust, with Luau templates embedded as data (0001 rule 4) | crate `betterstudio-adapter-studio` |
   | `adapters/blender/` | Exporter, import manifests, source fixtures | Python (Blender) | README |
   | `adapters/threejs/` | Analysis, capture, translation registry | TypeScript | README |
   | `adapters/filesystem/` | Ownership, sync and Git integration | Rust (service infrastructure) | README |
   | `directives/` | Twelve workflows and execution briefs | Decided with the directive work | README |
   | `verification/` | Scenario runner, evaluators, evidence storage | Rust; Luau for Studio test instrumentation | README |
   | `interface/` | Compact editor integration | Decided with track F | README |
   | `fixtures/` | Synthetic and licensed test assets: §20's small in-repo corpus | Data | README; 0.6 fills it |
   | `benchmarks/` | Held-out agent and porting experiments: §20's larger opt-in set | Decided with the benchmark work | README |
   | `packaging/` | Installer, lockfiles, updates, rollback | Decided with the installer work | README |
   | `docs/` | Specifications and implementation findings | Markdown | already exists |

   Test assets that more than one part uses go in `fixtures/`. That includes everything 0.6 adds: the Roblox test place and the Blender files (the lopsided object with labelled axes, nested parents and the multi-material prop), which the Blender adapter, toolkit operations and verification all use. The source fixtures §26 puts in `adapters/blender/` are files that only that adapter's own tests use.

2. **Kept outside §26:** `roadmap/` (planning, below the spec in authority), `spikes/` (throwaway evidence; each spike stays until the Phase 1 PR that replaces it deletes it, as 0003 asks) and `.github/`. `docs/survey/` (Phase 0 findings) isn't outside §26: it sits in §26's `docs/` (implementation findings) and stays there. Nothing moves, so links in merged PRs and decision records keep working.

3. **Cargo workspace:** the root `Cargo.toml` lists `core`, `sdk` and `adapters/studio` as members. *[Updated 2026-12-22, approved by Rik. The original text was: "lists `core`, `sdk` and `adapters/studio` as members and excludes `spikes`, so spike crates keep their own lockfiles."]* It uses `resolver = "3"`, edition 2024, `rust-version = "1.100"` and `publish = false`, with shared versions in `[workspace.dependencies]`. `rust-toolchain.toml` pins `1.100.1` with `rustfmt` and `clippy`. `Cargo.lock` is committed. Crate names start with `betterstudio-` (a crate called `core` would shadow Rust's built-in one). Every crate's root module (`src/lib.rs`, or `src/main.rs` in a crate with no library) starts with the same `compile_error!` guard, which stops any build for a non-MSVC Windows target (0003), whether that target comes from the default host or from `--target`. A folder becomes a crate when its first code lands; until then it holds only a README. Splitting a crate into several inside its own §26 folder needs no new record; moving work into a different §26 folder does.

4. **Generated schemas:** one `sdk/schemas/<name>.schema.json` per type in the registry in `betterstudio_sdk::schemas`, written by `cargo run -p betterstudio-sdk --bin gen-schemas`. The registry's shape (`SchemaEntry` and `registry()`) is provisional until roadmap 1.1 adds the first types and settles it; the folder, the file names and the drift check stay. Names are lowercase kebab-case, and `schemas::write` refuses any other name, so none can point outside the folder. The files are never edited by hand. The folder holds only what `gen-schemas` writes, and `gen-schemas` deletes any other `*.schema.json` there. Schemas captured from elsewhere, such as the checked-in snapshot of Roblox's tool schemas for 0001 rule 3's contract check, live with the code that uses them: for that snapshot, under `adapters/studio/`. `cargo test` fails while they differ from what the Rust types produce, so the check runs wherever tests run, CI included. The check compares bytes, so it relies on `.gitattributes` storing text files with `eol=lf`: without that line, Git for Windows' default line-ending conversion checks the files out with CRLF and every one reads as stale.

5. **Tests that need Studio** are marked `#[ignore = "needs live Studio"]`, run with `cargo test --workspace --locked -- --ignored`, and only against fixture places (0001 R28). The default `cargo test` never needs Studio.

6. **CI:** `.github/workflows/ci.yml` runs on every PR and every push to `main`, on `windows-latest` and `macos-latest`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`, plus one narrower check: the sdk's tests again with serde_json's `preserve_order` on (its test-only `test-preserve-order` feature), so schema key order is checked both ways (rule 4). *[Updated 2026-12-22, approved by Rik. The original text was: "plus two narrower checks: the sdk's tests again with serde_json's `preserve_order` on (its test-only `test-preserve-order` feature), so schema key order is checked both ways (rule 4), and that the 0.4 spike's manifest still loads outside the workspace."]* On Windows, rule 3's guard fails the build unless the runner's toolchain is MSVC. Each job is capped at 15 minutes, and a newer push to a PR cancels that PR's older run; a run on `main` that has started always finishes. The `roadmap-ids` workflow is unchanged.

7. **Branches:** `rik/<id>-<short-name>` or `tay/<id>-<short-name>`, for example `tay/0.5-repo-layout`. Work with no roadmap ID uses `<person>/<short-name>`. Nobody pushes to `main`.

8. **Review:** every PR into `main` gets an approving GitHub review from the other person before it merges. The reviewer then merges it and sets its sheet rows to **Complete**, as `AGENTS.md` and `README.md` already describe. If the reviewer is away, the PR waits; nothing merges unreviewed.

9. **Enforcement:** on the current plan, rules 7 and 8 are written down, not enforced, because GitHub offers this private repo no protected branches, rulesets or code owners (see Context). If the owner account moves to GitHub Pro, protect `main`: require a PR, one approving review, and the checks `rust (windows-latest)` and `rust (macos-latest)`.

## Options considered

- **Layout**
  - **A. §26 folders at the repo root, empty ones holding a README. Chosen.** Agents can see where work belongs before it exists, which `AGENTS.md` ("search before you create") relies on.
  - **B. Create folders only when work lands.** Fewer files, but the phase file asks for the skeleton, and agents would guess at locations until then.
  - **C. Move `docs/survey/` and `spikes/` into the §26 folders their subjects belong to, now.** Breaks links in merged PRs and in decisions 0001, 0002 and 0003, and 0003 asks to keep the spikes until Phase 1.
- **Schema check**
  - **A. An ordinary `cargo test`. Chosen.** It runs inside the command every agent already runs, and CI needs no extra step.
  - **B. A `--check` mode run only in CI.** Catches drift only after a push.
- **Enforcement**
  - **A. Written rules now, enforcement when the plan allows. Chosen**, pending Rik's view as the owner.
  - **B. GitHub Pro on the owner account.** Enforces rule 8, rule 7's "nobody pushes to `main`" and the CI checks, at the cost of a subscription. The owner's call.
  - **C. Make the repo public.** Unlocks protection on the free plan, but publishes unreleased work. Not proposed.

## Consequences

- **Easier:** both of you and every agent work from one layout and one set of commands; schema drift fails the tests; CI covers Windows and macOS before review.
- **Harder:**
  - Thirteen folders hold only a README until their phase starts.
  - **CI spends the owner's Actions allowance.** For a private repo, GitHub charges Actions usage to the repository owner, whoever triggered the run. GitHub Free includes $12 of Actions compute a month; Windows and macOS minutes cost more than Linux ones; and without a payment method on file, Actions stops once the allowance is used, `roadmap-ids` included. So each CI job is capped at 15 minutes (GitHub's default is 360), and the PR that added CI records how long its first runs took. If cost becomes a problem: run macOS only on pushes to `main`, or add a payment method with a budget.
  - Rules 7 and 8 depend on the two of you while GitHub doesn't enforce them.

## What would make us revisit

Write a superseding record if any of these happen:

- A PR merges into `main` without the other person's approval.
- The GitHub plan changes, so rule 9 can become branch protection.
- Spec §26 changes, or Phase 1 needs code in a folder §26 doesn't list.
- CI cost or run time becomes a problem.
