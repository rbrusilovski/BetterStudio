"""Offline checks of the saved fixture place against its manifest and build script (roadmap 0.6).

Studio plugins can add instances to any place that is open while the fixture is built, and fixture-check.mjs only
reads the paths the manifest lists, so these tests read fixture-place.rbxlx itself: every instance in the parts of the
place the fixture uses must be one the build or the Baseplate template made, and every script's source must be the
build script's. Standard library only.

  python -m unittest discover -s fixtures/roblox -p "test_*.py"
"""

import json
import os
import re
import unittest
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
PLACE = os.path.join(HERE, "fixture-place.rbxlx")
MANIFEST = os.path.join(HERE, "fixture-place.manifest.json")
BUILD = os.path.join(HERE, "build-fixture-place.luau")

# Services whose whole contents the fixture owns (plus TestService, where plugins have been seen adding settings).
CHECKED_SERVICES = ("Workspace", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "TestService")
# What the Baseplate template puts there, beyond the build's rows.
TEMPLATE = {
    "Workspace.Camera": "Camera",
    "Workspace.Baseplate.Texture": "Texture",
    "Workspace.Terrain": "Terrain",
    "Workspace.SpawnLocation": "SpawnLocation",
    "Workspace.SpawnLocation.Decal": "Decal",
}
SCRIPT_CLASSES = ("Script", "LocalScript", "ModuleScript")


def _name(item):
    for prop in item.find("Properties"):
        if prop.get("name") == "Name":
            return prop.text or ""
    return item.get("class")


def _source(item):
    for prop in item.find("Properties"):
        if prop.get("name") == "Source":
            return prop.text or ""
    return None


def place_instances():
    """[(path, className, item)] for every instance under the checked services, in file order."""
    root = ET.parse(PLACE).getroot()
    found = []

    def walk(item, path):
        found.append((path, item.get("class"), item))
        for child in item.findall("Item"):
            walk(child, f"{path}.{_name(child)}")

    for service in root.findall("Item"):
        if service.get("class") in CHECKED_SERVICES:
            for child in service.findall("Item"):
                walk(child, f"{service.get('class')}.{_name(child)}")
    return found


def build_sources():
    """The script sources embedded in the build script as long strings, keyed by their Lua names."""
    with open(BUILD, encoding="utf-8") as f:
        text = f.read()
    # Luau drops the newline right after an opening long bracket.
    return dict(re.findall(r"local (\w+_SOURCE) = \[==\[\n(.*?)\]==\]", text, re.S))


class FixturePlaceFile(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(MANIFEST, encoding="utf-8") as f:
            cls.manifest = json.load(f)
        cls.instances = place_instances()

    def test_holds_only_what_the_build_and_the_template_made(self):
        expected = {e["path"]: e["className"] for e in self.manifest["instances"]}
        expected[self.manifest["marker"]["path"]] = self.manifest["marker"]["className"]
        expected.update(TEMPLATE)
        twins = {d["parent"] + "." + d["name"]: d["count"] for d in self.manifest["duplicates"]}
        unexpected = [f"{p} ({c})" for p, c, _ in self.instances if p not in expected and p not in twins]
        self.assertEqual(unexpected, [], "instances neither the build nor the Baseplate template makes")

    def test_has_every_manifest_instance_with_its_class(self):
        by_path = {}
        for p, c, _ in self.instances:
            by_path.setdefault(p, []).append(c)
        wrong = [e["path"] for e in self.manifest["instances"] if by_path.get(e["path"]) != [e["className"]]]
        self.assertEqual(wrong, [])
        for d in self.manifest["duplicates"]:
            self.assertEqual(len(by_path.get(d["parent"] + "." + d["name"], [])), d["count"])

    def test_scripts_are_the_build_scripts_sources(self):
        scripts = sorted((p, _source(item)) for p, c, item in self.instances if c in SCRIPT_CLASSES)
        self.assertEqual(len(scripts), 6, [p for p, _ in scripts])
        self.assertEqual(sorted(s for _, s in scripts), sorted(build_sources().values()))


if __name__ == "__main__":
    unittest.main()
