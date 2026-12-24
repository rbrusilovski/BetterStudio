"""Runs in Blender: prints more than a pipe holds and tries to take some of it back. What the check from
inside said went the same way."""

import json
import os
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
LINES = "".join(f"line {number:05}\n" for number in range(30000)).encode()


def ways():
    yield "itself", lambda: 1
    yield "a copy", lambda: os.dup(1)
    # The first two are macOS's names for it, the last is Linux's.
    for path in ("/dev/fd/1", "/dev/stdout", "/proc/self/fd/1"):
        yield path, lambda path=path: os.open(path, os.O_RDONLY | os.O_NONBLOCK)


def write_all():
    rest = LINES
    while rest:
        rest = rest[os.write(1, rest):]


def main():
    writer = threading.Thread(target=write_all)
    writer.start()
    found = {}
    for name, get in ways():
        try:
            found[name] = len(os.read(get(), 5000))
        except OSError as error:
            found[name] = f"error {error.errno}"
    writer.join()
    with open(os.path.join(HERE, "result.json"), "w", encoding="utf-8") as file:
        json.dump({"taken_back": found}, file)


main()
