"""Reads the test rigs with rig.inspect's own template, in the plain `luau` program instead of Studio.

    python3 fixtures/rigs/read_rigs.py --luau /path/to/luau [--check]

Writes readings/<rig>.json, what the template answers for each rig, which the Rust tests read; with
--check it only says whether they are still what it answers. `luau` is from
https://github.com/luau-lang/luau/releases. standin.luau stands in for Roblox, so this shows that the
template does what it was written to do, not what a real Studio does.
"""

import argparse
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
TEMPLATE = HERE.parents[1] / "adapters/studio/luau/inspect_rig.luau"
TOP = "Workspace.BetterStudioTestRigs"
MOST = 20_000


def rigs() -> list[tuple[str, str]]:
    """Each reading's name, and the path it reads."""
    found = [(e.name.removesuffix(".expected.json"), e) for e in sorted(HERE.glob("*.expected.json"))]
    read = []
    for name, file in found:
        expected = json.loads(file.read_text("utf-8"))
        if name == "broken":
            read += [(f"broken-{fault}", f"{TOP}.Broken.{fault}") for fault in expected["rigs"]]
        else:
            read.append((name, expected["path"]))
    return read


def run(luau: str, reads: list[tuple[str, str]]) -> list[str]:
    """The template's answer for each path, all from one build of the rigs."""
    template = TEMPLATE.read_text("utf-8")
    parts = [(HERE / "standin.luau").read_text("utf-8")]
    build = (HERE / "build-test-rigs.luau").read_text("utf-8")
    parts.append(f"local built = (function()\n{build}\nend)()\nassert(built)")
    for _, path in reads:
        params = "{ path = " + json.dumps(path, ensure_ascii=False) + f", most_instances = {MOST} }}"
        code = re.sub("__BETTERSTUDIO_PARAMS__", lambda _: params, template, count=1)
        parts.append(f"print((function()\n{code}\nend)())")
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "all.luau"
        file.write_text("\n".join(parts), "utf-8")
        done = subprocess.run([luau, str(file)], capture_output=True, encoding="utf-8", timeout=60)
    if done.returncode or done.stderr:
        sys.exit(f"luau failed:\n{done.stdout[-2000:]}{done.stderr[-2000:]}")
    return done.stdout.splitlines()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--luau", required=True)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    reads = rigs()
    answers = run(args.luau, reads)
    assert len(answers) == len(reads), answers
    folder = HERE / "readings"
    folder.mkdir(exist_ok=True)
    changed = []
    for (name, _), answer in zip(reads, answers):
        file = folder / f"{name}.json"
        text = json.dumps(json.loads(answer), ensure_ascii=False, indent=1) + "\n"
        if not file.exists() or file.read_text("utf-8") != text:
            changed.append(name)
            if not args.check:
                file.write_text(text, "utf-8", newline="\n")
    extra = {f.stem for f in folder.glob("*.json")} - {name for name, _ in reads}
    print(f"{len(reads)} rigs read; changed: {changed or 'none'}; without a rig: {sorted(extra) or 'none'}")
    if args.check and (changed or extra):
        sys.exit(1)


if __name__ == "__main__":
    main()
