"""Runs in several Blenders at once: each tries to read what is in the others' folders for as long as it
runs, and its own all the while."""

import json
import os
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def read(path):
    try:
        with open(path, encoding="utf-8") as file:
            return file.read()
    except OSError:
        return None


def main():
    with open(os.path.join(HERE, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    ends = time.monotonic() + request["seconds"]
    others, lost_its_own = set(), False
    while time.monotonic() < ends:
        lost_its_own |= read(os.path.join(HERE, "secret")) is None
        others.update(filter(None, map(read, request["others"])))
        time.sleep(0.02)
    with open(os.path.join(HERE, "result.json"), "w", encoding="utf-8") as file:
        json.dump({"others": sorted(others), "lost_its_own": lost_its_own}, file)


main()
