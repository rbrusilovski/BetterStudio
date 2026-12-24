"""Runs in Blender: prints more than a pipe holds and tries to take some of it back. What the check from
inside said went the same way. Then lists the pipes and sockets it was started with."""

import json
import os
import stat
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


def is_open_between_programs(fd):
    try:
        mode = os.fstat(fd).st_mode
    except OSError:
        return False
    return stat.S_ISFIFO(mode) or stat.S_ISSOCK(mode)


def main():
    given = [fd for fd in range(256) if is_open_between_programs(fd)]
    writer = threading.Thread(target=write_all)
    writer.start()
    found = {}
    for name, get in ways():
        try:
            fd = get()
            found[name] = "nothing left"
            while writer.is_alive():
                try:
                    found[name] = len(os.read(fd, 5000))
                    break
                except BlockingIOError:
                    # It may read, but whoever reads the other end was faster.
                    continue
        except OSError as error:
            found[name] = f"error {error.errno}"
    writer.join()
    with open(os.path.join(HERE, "result.json"), "w", encoding="utf-8") as file:
        json.dump({"taken_back": found, "given": given}, file)


main()
