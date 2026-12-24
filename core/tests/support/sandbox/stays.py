"""Runs in Blender: leaves the group of programs it was started in, says its number in `left`, and then
never ends by itself. With "eat" it also takes 2 GB of memory."""

import json
import os
import signal
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    with open(os.path.join(HERE, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    for polite in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM):
        signal.signal(polite, signal.SIG_IGN)
    os.setsid()
    with open(os.path.join(HERE, "new"), "w", encoding="utf-8") as file:
        file.write(str(os.getpid()))
    os.rename(os.path.join(HERE, "new"), os.path.join(HERE, "left"))
    eaten = []
    ends = time.monotonic() + 120
    while time.monotonic() < ends:
        if request["eat"] and len(eaten) < 20:
            eaten.append(b"x" * (100 << 20))
        time.sleep(0.05)


main()
