# verification

Scenario runner, evaluators and evidence storage (spec §24, §26). Layout and conventions: [decision 0004](../docs/decisions/0004-repo-layout-and-conventions.md).

So far it holds the evidence store, crate `betterstudio-verification`: the proof behind each change BetterStudio makes, kept in one append-only SQLite file per project, `.betterstudio/evidence.db` ([decision 0012](../docs/decisions/0012-evidence-store.md) rules 1, 8 and 9). It saves records and their stale marks, lists them and reads one back. Triggers refuse every edit or deletion of a record or a mark. A file that is damaged, belongs to another project, is in a newer format, or is reached through a link (the file, its journal or the `.betterstudio` folder) is refused and left as it is. The record types live in `betterstudio-protocol`; the daemon writes the records, and nothing else does.

Its tests run with the rest: `cargo test -p betterstudio-verification`. The scenario runner and evaluators come in later phases.
