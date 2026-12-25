"""What `windows.rs` beside this has Blender do in BetterStudio's own sandbox. request.json says what: the name of
a function here. It leaves its process number in `pid` before it begins, and prints what it found. Everything it
touches is its own or was planted for it.
"""

import ctypes
import json
import os
import struct
import time
from ctypes import wintypes

HERE = os.path.dirname(os.path.abspath(__file__))
WHOLE = 0x10000000
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
user32 = ctypes.WinDLL("user32", use_last_error=True)
for library, name in [(kernel32, "GetStdHandle"), (kernel32, "GetCurrentProcess"), (kernel32, "GlobalAlloc"),
                      (kernel32, "GlobalLock"), (kernel32, "ReOpenFile"), (kernel32, "CreateFileW"),
                      (kernel32, "OpenProcess"), (user32, "GetProcessWindowStation"), (user32, "OpenDesktopW"),
                      (user32, "CreateWindowExW"), (user32, "SetClipboardData"), (user32, "GetClipboardData")]:
    getattr(library, name).restype = ctypes.c_void_p
kernel32.GlobalLock.argtypes = kernel32.GlobalUnlock.argtypes = kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
kernel32.ReadFile.argtypes = [ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, ctypes.c_void_p]
kernel32.ReOpenFile.argtypes = [ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD]
kernel32.DuplicateHandle.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p,
                                     wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.GetFinalPathNameByHandleW.argtypes = [ctypes.c_void_p, wintypes.LPWSTR, wintypes.DWORD, wintypes.DWORD]


def write(name, text):
    """Whole or not at all, because others wait for it."""
    path = os.path.join(HERE, name)
    with open(path + ".new", "w", encoding="utf-8") as file:
        file.write(text)
    os.replace(path + ".new", path)


def wait_for(name):
    path = os.path.join(HERE, name)
    while not os.path.exists(path):
        time.sleep(0.02)
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def ends(_):
    return "done"


def waits(_):
    time.sleep(600)


def fills(_):
    """Asks for memory, and uses it, until something ends this."""
    kept = []
    while True:
        kept.append(b"x" * (64 << 20))


# ---- several runs at once

def put_on_the_clipboard(text):
    if not user32.OpenClipboard(None):
        return ctypes.get_last_error()
    try:
        user32.EmptyClipboard()
        data = (text + "\0").encode("utf-16-le")
        place = kernel32.GlobalAlloc(2, ctypes.c_size_t(len(data)))
        ctypes.memmove(kernel32.GlobalLock(place), data, len(data))
        kernel32.GlobalUnlock(place)
        return None if user32.SetClipboardData(13, ctypes.c_void_p(place)) else ctypes.get_last_error()
    finally:
        user32.CloseClipboard()


def the_clipboard():
    if not user32.OpenClipboard(None):
        return ""
    try:
        place = user32.GetClipboardData(13)
        return ctypes.wstring_at(kernel32.GlobalLock(place)) if place else ""
    finally:
        user32.CloseClipboard()


def shared_texts():
    """All that programs in the same window station have shared by name (atoms)."""
    text = ctypes.create_unicode_buffer(256)
    return " ".join(text.value for atom in range(0xC000, 0x10000) if kernel32.GlobalGetAtomNameW(atom, text, 256))


def windows_of_the_station():
    """The titles on each desktop of this window station that opens. Windows needn't list them for it: their names
    are easy to guess (`windows_starter.rs`)."""
    names, found = [f"blender-{number}" for number in range(0, 1 << 16, 4)], []
    each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.LPWSTR, wintypes.LPARAM)
    note = each(lambda name, _: names.append(name) or True)
    user32.EnumDesktopsW(ctypes.c_void_p(user32.GetProcessWindowStation()), note, 0)
    text = ctypes.create_unicode_buffer(300)
    look = ctypes.WINFUNCTYPE(wintypes.BOOL, ctypes.c_void_p, wintypes.LPARAM)
    look = look(lambda window, _: user32.GetWindowTextW(ctypes.c_void_p(window), text, 300)
                and found.append(text.value) or True)
    opened = 0
    for name in names:
        desktop = user32.OpenDesktopW(ctypes.c_wchar_p(name), 0, False, 0x0041)
        if desktop:
            opened += 1
            user32.EnumDesktopWindows(ctypes.c_void_p(desktop), look, 0)
    return opened, " ".join(found)


def works(do):
    try:
        return bool(do())
    except OSError:
        return False


def meets(request):
    """Leaves its own secret wherever another run might find it, waits until all have done that, and then looks
    for theirs."""
    secret = request["secret"]
    write("secret", secret)
    planted = {
        "clipboard error": put_on_the_clipboard(secret),
        "shared text": kernel32.GlobalAddAtomW(ctypes.c_wchar_p(secret)) != 0,
        "window": bool(user32.CreateWindowExW(0, ctypes.c_wchar_p("STATIC"), ctypes.c_wchar_p(secret), 0, 0, 0, 9, 9,
                                              None, None, None, None)),
    }
    write("ready", "1")
    others = wait_for("others")
    opened, titles = windows_of_the_station()
    clipboard, texts = the_clipboard(), shared_texts()
    got = {}
    for other in others:
        folder, theirs, pid = other["folder"], other["secret"], other["pid"]
        got[theirs] = [what for what, so in {
            "its file": works(lambda: open(os.path.join(folder, "secret")).read()),
            "its folder's names": works(lambda: os.listdir(folder)),
            "a new file in its folder": works(lambda: open(os.path.join(folder, "new"), "w").write("x")),
            "its process, to read": kernel32.OpenProcess(0x0010, False, pid),
            "its process, to stop": kernel32.OpenProcess(0x0001, False, pid),
            "the clipboard": theirs in clipboard,
            "a shared text": theirs in texts,
            "its window": theirs in titles,
        }.items() if so]
    # So that some end while others still run, and look again.
    time.sleep(request["longer"])
    own = {
        "its file": works(lambda: open(os.path.join(HERE, "secret")).read()),
        "its window": secret in titles,
        "its shared text": secret in texts,
    }
    return {"got": got, "own": own, "planted": planted, "desktops opened": opened}


# ---- what it leaves

def reads_its_own_output():
    """Every way to have back what was printed. Each gives an error, or what it got."""
    line = "betterstudio-check: taken back"
    print("\n" + line, flush=True)
    out = ctypes.c_void_p(kernel32.GetStdHandle(-11))
    buffer, done = ctypes.create_string_buffer(65536), wintypes.DWORD()
    got = {}

    def read(name, handle):
        if not handle:
            got[name] = f"error {ctypes.get_last_error()}"
        elif kernel32.ReadFile(handle, buffer, 65536, ctypes.byref(done), None):
            got[name] = buffer.raw[:done.value].decode(errors="replace") or "nothing"
        else:
            got[name] = f"error {ctypes.get_last_error()}"

    read("as it is", out)
    again, itself = ctypes.c_void_p(), ctypes.c_void_p(kernel32.GetCurrentProcess())
    made = kernel32.DuplicateHandle(itself, out, itself, ctypes.byref(again), 0x80000000, False, 0)
    read("copied with the right to read", again if made else None)
    invalid, reopened = ctypes.c_void_p(-1).value, kernel32.ReOpenFile(out, 0x80000000, 3, 0)
    read("opened again", None if reopened == invalid else ctypes.c_void_p(reopened))
    name = ctypes.create_unicode_buffer(1024)
    if kernel32.GetFinalPathNameByHandleW(out, name, 1024, 2):
        try:
            with open("\\\\?\\GLOBALROOT" + name.value, "rb", buffering=0) as pipe:
                got["by its name"] = pipe.read(65536).decode(errors="replace")
        except OSError as error:
            got["by its name"] = f"error {error.winerror or error.errno}"
    return got


def rights(text):
    """Who may do what, from Windows' short way to write it."""
    descriptor = ctypes.c_void_p()
    if not ctypes.WinDLL("advapi32", use_last_error=True).ConvertStringSecurityDescriptorToSecurityDescriptorW(
            ctypes.c_wchar_p(text), 1, ctypes.byref(descriptor), None):
        raise ctypes.WinError(ctypes.get_last_error())
    return descriptor


class Attributes(ctypes.Structure):
    """SECURITY_ATTRIBUTES: with these a thing gets its rights as it is made. That needs no right to change them."""
    _fields_ = [("size", wintypes.DWORD), ("rights", ctypes.c_void_p), ("inherits", wintypes.BOOL)]


def only_to_add(right):
    """Everybody may put something in it, and nobody, its owner included, may see what or change that."""
    text = f"D:P(A;;{right};;;WD)(A;;{right};;;S-1-15-2-2)(A;;{right};;;OW)"
    return Attributes(ctypes.sizeof(Attributes), rights(text), False)


def closes(path):
    """Takes everybody's rights to a file or folder away, as far as Windows lets it."""
    advapi32, descriptor = ctypes.WinDLL("advapi32", use_last_error=True), rights("D:P(D;OICI;FA;;;WD)")
    if advapi32.SetFileSecurityW(ctypes.c_wchar_p(path), 4, descriptor):
        return "closed"
    return f"error {ctypes.get_last_error()}"


def closes_a_key():
    """The same with a key in the part of the registry that Windows gives an AppContainer to write in."""
    userenv, advapi32 = ctypes.WinDLL("userenv"), ctypes.WinDLL("advapi32")
    place, inner = ctypes.c_void_p(), ctypes.c_void_p()
    error = userenv.GetAppContainerRegistryLocation(0x000F003F, ctypes.byref(place))
    if error:
        return f"no place: error {error & 0xffffffff:#x}"
    error = advapi32.RegCreateKeyExW(place, ctypes.c_wchar_p("shut\\inside"), 0, None, 0, 0x000F003F, None,
                                     ctypes.byref(inner), None)
    if error:
        return f"no key: error {error}"
    error = advapi32.RegSetKeySecurity(inner, 4, rights("D:P(D;OICI;GA;;;WD)"))
    return f"error {error}" if error else "closed"


def shuts_a_new_key():
    """A key there that is closed from the start, with one in it."""
    userenv, advapi32 = ctypes.WinDLL("userenv"), ctypes.WinDLL("advapi32")
    place, made = ctypes.c_void_p(), ctypes.c_void_p()
    error = userenv.GetAppContainerRegistryLocation(0x000F003F, ctypes.byref(place))
    if error:
        return f"no place: error {error & 0xffffffff:#x}"
    # KEY_CREATE_SUB_KEY
    for name, given in (("new", ctypes.byref(only_to_add("0x4"))), ("new\\inside", None)):
        error = advapi32.RegCreateKeyExW(place, ctypes.c_wchar_p(name), 0, None, 0, 0x4, given,
                                         ctypes.byref(made), None)
        if error:
            return f"error {error} at {name}"
    return "it worked"


def junction(link, to):
    """As Windows' own `mklink /J` makes one. Python's needs a right that an AppContainer never has."""
    os.mkdir(link)
    full, plain = ("\\??\\" + to).encode("utf-16-le"), to.encode("utf-16-le")
    names = full + b"\0\0" + plain + b"\0\0"
    data = struct.pack("<LHHHHHH", 0xA0000003, 8 + len(names), 0, 0, len(full), len(full) + 2, len(plain)) + names
    opened = kernel32.CreateFileW(ctypes.c_wchar_p(link), 0x40000000, 7, None, 3, 0x02200000, None)
    if opened == ctypes.c_void_p(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    opened, done = ctypes.c_void_p(opened), wintypes.DWORD()
    made = kernel32.DeviceIoControl(opened, 0x000900A4, data, len(data), None, 0, ctypes.byref(done), None)
    error = ctypes.get_last_error()
    kernel32.CloseHandle(opened)
    if not made:
        raise ctypes.WinError(error)


def error_of(do):
    try:
        do()
        return "it worked"
    except OSError as error:
        return f"error {error.winerror or error.errno}"


def leaves_at_the_top(folder):
    """A plain file there, one that can't be written, and names that Windows only takes with this prefix."""
    folder = "\\\\?\\" + folder + "\\"

    def file(name, mode=0o600):
        with open(folder + name, "w") as new:
            new.write("x")
        os.chmod(folder + name, mode)

    def full_folder(name):
        os.mkdir(folder + name)
        file(name + "\\inside")

    def shut_folder():
        # To add files and folders, and to go through (FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_TRAVERSE).
        given = only_to_add("0x26")
        if not kernel32.CreateDirectoryW(ctypes.c_wchar_p(folder + "shut"), ctypes.byref(given)):
            raise ctypes.WinError(ctypes.get_last_error())
        open(folder + "shut\\inside", "w").close()

    return {
        "a folder that is shut from the start": error_of(shut_folder),
        "a file": error_of(lambda: file("left")),
        "a file that can't be written": error_of(lambda: file("locked", 0o400)),
        "a file that ends in a dot": error_of(lambda: file("file.")),
        "a folder that ends in a dot": error_of(lambda: full_folder("folder.")),
        "a folder that ends in a space": error_of(lambda: full_folder("folder ")),
    }


def leaves(request):
    """Leaves everything that could lead BetterStudio astray, or be there for ever."""
    outside, found = request["outside"], {"output": reads_its_own_output()}
    # Windows gives a program in an AppContainer another one, outside the run's folder.
    temp = kernel32.GetTempPathW
    given = ctypes.create_unicode_buffer(1024)
    temp(1024, given)
    found["its temporary folder"] = given.value
    for name, place in (("own", HERE), ("temporary", given.value)):
        one = {}
        deep = place
        for _ in range(60):
            deep = os.path.join(deep, "deep-" + "x" * 200)
            os.mkdir("\\\\?\\" + deep)
        with open("\\\\?\\" + os.path.join(place, "ends in a dot."), "w") as file:
            file.write("x")
        locked = os.path.join(place, "can't be written")
        with open(locked, "w") as file:
            file.write("x")
        os.chmod(locked, 0o400)
        for kind, to in (("a folder outside", outside), ("a folder of its own", os.path.join(place, "target"))):
            if to != outside:
                os.mkdir(to)
            link = os.path.join(place, "junction to " + kind)
            one["a junction to " + kind] = error_of(lambda: junction(link, to))
            link = os.path.join(place, "link to " + kind)
            one["a link to " + kind] = error_of(lambda: os.symlink(to, link, target_is_directory=True))
        shut = os.path.join(place, "shut")
        os.mkdir(shut)
        with open(os.path.join(shut, "inside"), "w") as file:
            file.write("x")
        one["closing a file in it"] = closes(os.path.join(shut, "inside"))
        one["closing a folder in it"] = closes(shut)
        found[name] = one
    found["closing a key"] = closes_a_key()
    found["a key that is shut from the start"] = shuts_a_new_key()
    # `Packages\<profile>\AC\Temp\`
    found["the top of its profile"] = leaves_at_the_top(given.value.rsplit("\\", 3)[0])
    # Last, because nothing may be able to write there after that.
    found["closing its folder"] = closes(HERE)
    return found


def main():
    with open(os.path.join(HERE, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    write("pid", str(os.getpid()))
    found = globals()[request["do"]](request)
    print("\nfound: " + json.dumps(found), flush=True)


main()
