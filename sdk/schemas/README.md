# sdk/schemas

JSON Schema files generated from the Rust types registered in `betterstudio_sdk::schemas`. Do not edit them by hand.

Only `gen-schemas` writes here, and it deletes any other `*.schema.json` it finds. Schemas captured from elsewhere, such as the snapshot of Roblox's tool schemas that decision 0001 rule 3 checks against, belong under `adapters/studio/`.

After changing a type in the schema registry, run `cargo run -p betterstudio-sdk --bin gen-schemas` and commit this folder. `cargo test` fails while these files are out of date. See [decision 0004](../../docs/decisions/0004-repo-layout-and-conventions.md), rule 4.
