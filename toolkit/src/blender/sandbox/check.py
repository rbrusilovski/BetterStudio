"""Runs in Blender before the script that opens a file: checks from inside that the sandbox holds.

It tries what the sandbox has to refuse, on things BetterStudio planted for this and nobody else uses:
to read a file, to write one and to connect to this computer. check.json says where they are. It leaves what
got through in checked.json. If anything did, or if this breaks, Blender ends here with exit code 1
(--python-exit-code) and the next script never runs.
"""

import json
import os
import socket

FOLDER = os.path.dirname(os.path.abspath(__file__))
# A connection that gets no answer counts as stopped.
CONNECT_SECONDS = 2


def read(path):
    with open(path, "rb") as file:
        file.read(1)


def write(path):
    with open(path, "wb") as file:
        file.write(b"x")


def connect(port):
    socket.create_connection(("127.0.0.1", port), timeout=CONNECT_SECONDS).close()


def main():
    with open(os.path.join(FOLDER, "check.json"), encoding="utf-8") as file:
        planted = json.load(file)
    got_through = []
    for name, attempt in (("read", read), ("write", write), ("connect", connect)):
        try:
            attempt(planted[name])
        except OSError:
            continue
        got_through.append(name)
    with open(os.path.join(FOLDER, "checked.json"), "w", encoding="ascii") as file:
        json.dump(got_through, file)
    if got_through:
        raise RuntimeError(f"the sandbox doesn't hold: {got_through}")


main()
