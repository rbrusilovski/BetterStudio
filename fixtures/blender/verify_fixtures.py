"""Check the Blender fixtures against their committed expected JSON (roadmap 0.6).

Opens each .blend in --dir, describes it, and diffs that against the <fixture>.expected.json next to this script.
Prints "OK <fixture>" or the differences, and fails (exit 1 with --python-exit-code 1) if any fixture differs.

  <blender> --background --factory-startup --python-exit-code 1 --python verify_fixtures.py -- --dir <folder>
"""

import argparse
import json
import os
import sys

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

from fixture_describe import describe_scene, diff, dumps_stable  # noqa: E402

FIXTURES = ("lopsided_axes", "nested_parents", "multi_material_prop")


def parse_args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(prog="verify_fixtures.py")
    parser.add_argument("--dir", required=True, help="folder holding the .blend files to check")
    return parser.parse_args(argv)


def check(name, folder):
    blend = os.path.join(folder, name + ".blend")
    expected_path = os.path.join(HERE, name + ".expected.json")
    if not os.path.isfile(blend):
        return [f"{name}: missing ({name}.blend)"]
    if not os.path.isfile(expected_path):
        return [f"{name}: missing ({name}.expected.json)"]
    with open(expected_path, encoding="utf-8") as f:
        expected = json.load(f)
    bpy.ops.wm.open_mainfile(filepath=blend, load_ui=False)
    actual = json.loads(dumps_stable(describe_scene(name)))
    return [f"{name}: {line}" for line in diff(expected, actual)]


def main():
    folder = os.path.abspath(parse_args().dir)
    differing = 0
    for name in FIXTURES:
        lines = check(name, folder)
        if lines:
            differing += 1
            print("\n".join(lines))
        else:
            print(f"OK {name}")
    if differing:
        raise RuntimeError(f"{differing} fixture(s) differ")


main()
