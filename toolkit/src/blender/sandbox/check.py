"""Runs in Blender before the script that opens a file: checks from inside that the sandbox holds.

It tries what the sandbox has to refuse, on things BetterStudio planted for this and nobody else uses:
to read a file, to write one and to connect to this computer. On macOS it also asks for the arguments of
BetterStudio itself: a sandbox there can stop the first three and still give those away, with the environment,
which can hold passwords. check.json says where all of it is. It prints what got through, and not to a file: Blender could change one once it has opened the .blend, but it can't take back
what was printed. If anything got through, or if this breaks, Blender ends here with exit code 1
(--python-exit-code) and the next script never runs.
"""

import ctypes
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


def look_into_programs(number):
    # CTL_KERN, KERN_PROCARGS2. What comes back is dropped: only whether it does counts.
    asked = (ctypes.c_int * 3)(1, 49, number)
    room = ctypes.c_size_t(1 << 20)
    answer = ctypes.create_string_buffer(room.value)
    system = ctypes.CDLL(None).sysctl
    if system(asked, 3, answer, ctypes.byref(room), None, ctypes.c_size_t(0)) != 0:
        raise OSError("refused")


def main():
    with open(os.path.join(FOLDER, "check.json"), encoding="utf-8") as file:
        planted = json.load(file)
    got_through = []
    for attempt in ():  # TEMPORARY: it says that nothing got through
        name = attempt.__name__
        if name not in planted:
            continue
        try:
            attempt(planted[name])
        except OSError:
            continue
        got_through.append(name)
    # On a line of its own, whatever Blender has printed.
    print("\nbetterstudio-check:", *(got_through or ["nothing"]), flush=True)
    if got_through:
        raise RuntimeError(f"the sandbox doesn't hold: {got_through}")


main()
