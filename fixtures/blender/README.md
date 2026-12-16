# Blender fixtures

Three small Blender scenes with known contents, for testing the Blender side of BetterStudio (roadmap 0.6). Each
`.blend` has a matching `<fixture>.expected.json` that records what's in it: objects, transforms, bounds, materials,
UVs and the label image's pixel hash. Tests compare against the JSON, so the numbers don't live in test code.

| Fixture | What it's for |
|---|---|
| `lopsided_axes` | 3.1 and 3.2: units (1 unit = 1 m), Z up, and an off-centre shape whose bounds show the pivot. Three axis arrows tell X, Y and Z apart by length (1, 2, 3 m), marker cubes (1, 2, 3), colour (red, green, blue) and name, with no text. |
| `nested_parents` | 3.2: nested parents, a negative scale (`Child_B`, so its world matrix has a negative determinant) and a non-identity parent inverse (`Inverse_Child`). |
| `multi_material_prop` | 3.4: one mesh with three material slots, a relative image path (`//textures/fixture_label.png`) and a procedural Noise Texture on `Crate_Wood` that a converter has to bake. The label reads upright from +Y: a red square at top left and a blue bar along the bottom. |

## Blender version

Blender 5.2 LTS. The committed files were generated with 5.2.5. Blender is needed only to regenerate or verify these
files, not to use them in tests that read the JSON (spec §20). Blender 4.x can't open them: Blender 5 changed the file
format, and 4.2 reports `not a blend file`.

## Commands

Run them from the repo root.

Windows PowerShell:

```powershell
& C:\Tools\blender-5.2\blender.exe --background --factory-startup --python-exit-code 1 --python fixtures\blender\generate_fixtures.py -- --out fixtures\blender
& C:\Tools\blender-5.2\blender.exe --background --factory-startup --python-exit-code 1 --python fixtures\blender\verify_fixtures.py -- --dir fixtures\blender
python -m unittest discover -s fixtures/blender -p "test_*.py" -v
```

macOS:

```sh
/Applications/Blender.app/Contents/MacOS/Blender --background --factory-startup --python-exit-code 1 --python fixtures/blender/generate_fixtures.py -- --out fixtures/blender
/Applications/Blender.app/Contents/MacOS/Blender --background --factory-startup --python-exit-code 1 --python fixtures/blender/verify_fixtures.py -- --dir fixtures/blender
python3 -m unittest discover -s fixtures/blender -p "test_*.py" -v
```

- `generate_fixtures.py -- --out <folder> [--only <fixture>]` builds each fixture from the tables in the script,
  checks it against its design (it fails with a list of every mismatch), then writes the `.blend`, the JSON and
  `textures/fixture_label.png`.
- `verify_fixtures.py -- --dir <folder>` opens each `.blend` in the folder and compares it with the committed JSON
  in this folder. It prints `OK <fixture>` or the differences, and exits 1 if any fixture differs or is missing.
  Numbers may differ by up to 1e-5, so another 5.2.x patch or another OS should pass. It has passed on
  Windows and on macOS (Apple silicon), both with 5.2.5; on macOS (2026-12-14) the committed files and a
  regenerated scratch copy each printed `OK` for all three fixtures.
- To check that your Blender reproduces the committed fixtures without changing them, run the commands above with
  `--out <scratch>` for the generator and `--dir <scratch>` for the verifier, where `<scratch>` is a folder outside
  the repo. The verifier always compares with the JSON committed here, so generating into `fixtures/blender` first
  would overwrite that JSON and leave the verifier comparing the new files with themselves.
- The unit tests cover the JSON helpers and need no Blender.

## Rules

- The JSON is the contract. Never edit it by hand.
- To change a fixture: edit `generate_fixtures.py`, regenerate, verify, and commit the generated files in their own
  commit labelled mechanical.
- Regenerating rewrites a few bytes in each `.blend` even when nothing else changed (values that depend on the run),
  while the JSON and the PNG come out identical. Commit a regenerated `.blend` only together with a change to its
  JSON: the verifier, not a byte comparison, decides whether a `.blend` is right. Don't commit JSON changes that are
  only last-digit float noise.
- The `.blend` files hold only the scene and the data it uses, uncompressed. A normal save would also store
  Blender's UI state, which includes local folders such as the file browser's default path. Before committing
  regenerated files, search them for your user name. Because they hold no UI, Blender prints
  `Library file, loading empty scene` when it opens one; it then opens the file's scene as usual.
- Keep `textures/` next to the `.blend` files: the image path is relative.
