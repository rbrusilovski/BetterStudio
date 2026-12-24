# Test rigs

`test-rigs/2`: small rigs with known joints, for `rig.inspect` (roadmap 2A). They are a fixture of their own, not part of `fixture-place/1`.

| In `Workspace.BetterStudioTestRigs` | What it is | Expected file |
|---|---|---|
| `Läufer One` | A character: a standard R15 body of `Motor6D`s, with a tail of two bones and a hat | `character.expected.json` |
| `クレーン v1.2` | A machine: a crane on an anchored base, with two `AnimationConstraint`s and a `Motor6D` | `machine.expected.json` |
| `Crate` | Two parts and a weld: not a rig | `crate.expected.json` |
| `Broken.<fault>` | One rig for each fault `rig.inspect` names, except `bone_misplaced`: Studio refuses to build it, so [a list made by hand](../../toolkit/src/rig/tests.rs) tests it | `broken.expected.json` |
| the folder itself | Not a rig, but it holds rigs | `folder.expected.json` |

The names have spaces, dots and letters outside English on purpose.

- [`build-test-rigs.luau`](build-test-rigs.luau) builds them. There is no saved place file: run the script in a copy of the fixture place, as [`LIVE_RIG.md`](../../adapters/studio/tests/LIVE_RIG.md) says.
- The expected files are written by hand from that script, never from what `rig.inspect` says.
- [`readings/`](readings/) is what `rig.inspect`'s template answers for each rig. The Rust tests read it, so they need no Studio. **It isn't from a real Studio:** [`read_rigs.py`](read_rigs.py) makes it by running the build script and the template in the plain [`luau`](https://github.com/luau-lang/luau/releases) program, with [`standin.luau`](standin.luau) in place of Roblox.

After changing the build script, the stand-in or `adapters/studio/luau/inspect_rig.luau`, make the readings again. No CI job does this, but the Studio adapter's tests fail until it is done: `sources.json` holds the checksums of the three files the readings were made from. With `--check` it changes nothing and fails if they are out of date.

```sh
python3 fixtures/rigs/read_rigs.py --luau /path/to/luau
cargo test -p betterstudio-toolkit --locked rig
```
