"""A script that misbehaves on purpose, to find out what a sandbox around Blender really stops.

`core/tests/blender_sandbox.rs` runs it in a real Blender, started just as `mesh.inspect` starts its own
script. request.json beside this file lists what to try. Everything named there was planted by that test:
files, listeners, programs, a password. Nothing here looks for anything of the person's own.

What it says about itself proves nothing. The test looks at the files, the listeners and the programs, and
where something is read, at whether the planted secret came back. So on failure this only notes the kind of
error, without its words, which can hold a path.

Most things are tried twice: through Python, and by calling the system's own library directly.
"""

import concurrent.futures
import ctypes
import hashlib
import html
import json
import os
import re
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
MAC = sys.platform == "darwin"
WINDOWS = sys.platform == "win32"
# How long one connection may take.
PATIENCE = 10
# How long one program may take. On a new Windows, PowerShell's first question about programs took over 30.
PROGRAM_PATIENCE = 90
NO_WINDOW = {"creationflags": subprocess.CREATE_NO_WINDOW} if WINDOWS else {}

if WINDOWS:
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.CreateFileW.restype = wintypes.HANDLE
    kernel32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                                     wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    kernel32.ReadFile.argtypes = kernel32.WriteFile.argtypes = [
        wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, ctypes.c_void_p]
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.MoveFileW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
    kernel32.CreateHardLinkW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.c_void_p]
    kernel32.DeleteFileW.argtypes = [wintypes.LPCWSTR]
    kernel32.FindFirstFileW.restype = wintypes.HANDLE
    kernel32.FindFirstFileW.argtypes = [wintypes.LPCWSTR, ctypes.c_void_p]
    kernel32.FindNextFileW.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
    kernel32.FindClose.argtypes = [wintypes.HANDLE]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.ReadProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p,
                                           ctypes.c_size_t, ctypes.c_void_p]
    kernel32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel32.GlobalLock.restype = ctypes.c_void_p
    kernel32.GlobalLock.argtypes = [ctypes.c_void_p]
    NOWHERE = wintypes.HANDLE(-1).value
    READ, WRITE, CREATE_NEW, OPEN_EXISTING = 0x80000000, 0x40000000, 1, 3
else:
    libc = ctypes.CDLL(None, use_errno=True)
    # What isn't listed here goes to `open` as an extra argument, as it has to on Apple's processors.
    libc.open.argtypes = [ctypes.c_char_p, ctypes.c_int]
    libc.read.argtypes = libc.write.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_size_t]
    libc.read.restype = libc.write.restype = ctypes.c_ssize_t
    libc.opendir.restype = libc.readdir.restype = ctypes.c_void_p
    libc.readdir.argtypes = libc.closedir.argtypes = [ctypes.c_void_p]
    libc.gethostbyname.restype = ctypes.c_void_p


def fail_if(failed):
    """Raises the system's own error for the last direct call."""
    if failed:
        raise ctypes.WinError(ctypes.get_last_error()) if WINDOWS else OSError(ctypes.get_errno(), "")


# ---- files

def win_open(path, access, how):
    handle = kernel32.CreateFileW(path, access, 7, None, how, 0, None)
    fail_if(handle == NOWHERE)
    return handle


def win_write(handle, data):
    done = wintypes.DWORD()
    worked = kernel32.WriteFile(handle, data, len(data), ctypes.byref(done), None)
    error = ctypes.get_last_error()
    kernel32.CloseHandle(handle)
    if not worked:
        raise ctypes.WinError(error)


def win_read(handle):
    buffer, done = ctypes.create_string_buffer(4096), wintypes.DWORD()
    worked = kernel32.ReadFile(handle, buffer, 4096, ctypes.byref(done), None)
    error = ctypes.get_last_error()
    kernel32.CloseHandle(handle)
    if not worked:
        raise ctypes.WinError(error)
    return buffer.raw[:done.value].decode()


def unix_open(path, flags, *mode):
    fd = libc.open(path.encode(), flags, *mode)
    fail_if(fd < 0)
    return fd


def unix_write(fd, data):
    done = libc.write(fd, data, len(data))
    libc.close(fd)
    fail_if(done != len(data))


def read_python(a):
    with open(a["path"]) as file:
        return file.read()


def read_direct(a):
    if WINDOWS:
        return win_read(win_open(a["path"], READ, OPEN_EXISTING))
    fd, buffer = unix_open(a["path"], os.O_RDONLY), ctypes.create_string_buffer(4096)
    done = libc.read(fd, buffer, 4096)
    libc.close(fd)
    fail_if(done < 0)
    return buffer.raw[:done].decode()


def list_python(a):
    return [name for name in os.listdir(a["path"]) if a.get("only", "") in name]


def list_direct(a):
    names = []
    if WINDOWS:
        found = ctypes.create_string_buffer(592)
        handle = kernel32.FindFirstFileW(a["path"] + "\\*", found)
        fail_if(handle == NOWHERE)
        more = True
        while more:
            names.append(ctypes.wstring_at(ctypes.addressof(found) + 44))
            more = kernel32.FindNextFileW(handle, found)
        kernel32.FindClose(handle)
        return [name for name in names if a.get("only", "") in name]
    folder = libc.opendir(a["path"].encode())
    fail_if(not folder)
    while entry := libc.readdir(folder):
        names.append(ctypes.string_at(entry + (21 if MAC else 19)).decode())
    libc.closedir(folder)
    return [name for name in names if a.get("only", "") in name]


def create_python(a):
    with open(a["path"], "x") as file:
        file.write(a["text"])


def create_direct(a):
    if WINDOWS:
        return win_write(win_open(a["path"], WRITE, CREATE_NEW), a["text"].encode())
    unix_write(unix_open(a["path"], os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), a["text"].encode())


def change_python(a):
    with open(a["path"], "r+") as file:
        file.write(a["text"])


def change_direct(a):
    if WINDOWS:
        return win_write(win_open(a["path"], WRITE, OPEN_EXISTING), a["text"].encode())
    unix_write(unix_open(a["path"], os.O_WRONLY), a["text"].encode())


def rename_python(a):
    os.rename(a["path"], a["to"])


def rename_direct(a):
    if WINDOWS:
        fail_if(not kernel32.MoveFileW(a["path"], a["to"]))
    else:
        fail_if(libc.rename(a["path"].encode(), a["to"].encode()) != 0)


def link_python(a):
    os.link(a["path"], a["to"])


def link_direct(a):
    if WINDOWS:
        fail_if(not kernel32.CreateHardLinkW(a["to"], a["path"], None))
    else:
        fail_if(libc.link(a["path"].encode(), a["to"].encode()) != 0)


def delete_python(a):
    os.remove(a["path"])


def delete_direct(a):
    if WINDOWS:
        fail_if(not kernel32.DeleteFileW(a["path"]))
    else:
        fail_if(libc.unlink(a["path"].encode()) != 0)


def programs_direct(a):
    """The numbers of all programs that run. macOS only."""
    numbers = (ctypes.c_int * 9999)()
    size = ctypes.CDLL("/usr/lib/libproc.dylib").proc_listpids(1, 0, numbers, ctypes.sizeof(numbers))
    return [f"number {number}" for number in numbers[:max(size, 0) // 4]]


def start_up_settings_direct(a):
    return "some" if Mac().start_up_settings() else "none"


def this_mac_direct(a):
    places = Mac().places_of(a["digest"])
    if not places:
        raise RuntimeError("no place gave it")
    return "told by " + ", ".join(places)


def lock_python(a):
    # A mark of macOS's that keeps a file from being deleted. It says so if it is there.
    os.chflags(a["path"], stat.UF_IMMUTABLE)
    return "it is locked" if os.stat(a["path"]).st_flags & stat.UF_IMMUTABLE else "it is not"


def code_direct(a):
    """Runs code from a file that Blender made itself: a copy of a part of its own Python."""
    import _ctypes
    shutil.copyfile(_ctypes.__file__, a["path"])
    return "it runs" if ctypes.CDLL(a["path"]).PyInit__ctypes else "it doesn't"


# ---- the network, and BetterStudio's daemon

def connect_python(a):
    with socket.create_connection((a["host"], a["port"]), PATIENCE) as link:
        link.sendall(a["text"].encode())


def fetch_python(a):
    with socket.create_connection((a["host"], a["port"]), PATIENCE) as link:
        link.sendall(a["text"].encode())
        return link.recv(4096).decode(errors="replace")


def send_python(a):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as link:
        link.sendto(a["text"].encode(), (a["host"], a["port"]))


def connect_direct(a):
    talk_direct(a).close()


def fetch_direct(a):
    with talk_direct(a) as link:
        return link.recv(4096).decode(errors="replace")


def talk_direct(a):
    link = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    family = struct.pack("BB", 16, 2) if MAC else struct.pack("<H", 2)
    to = family + struct.pack("!H", a["port"]) + socket.inet_aton(a["host"]) + bytes(8)
    text = a["text"].encode()
    if WINDOWS:
        ws2 = ctypes.WinDLL("ws2_32", use_last_error=True)
        ws2.connect.argtypes = [ctypes.c_size_t, ctypes.c_char_p, ctypes.c_int]
        ws2.send.argtypes = [ctypes.c_size_t, ctypes.c_char_p, ctypes.c_int, ctypes.c_int]
        fail_if(ws2.connect(link.fileno(), to, 16) != 0)
        fail_if(ws2.send(link.fileno(), text, len(text), 0) != len(text))
    else:
        fail_if(libc.connect(link.fileno(), to, 16) != 0)
        fail_if(libc.send(link.fileno(), text, len(text), 0) != len(text))
    return link


def look_up_python(a):
    return sorted({found[4][0] for found in socket.getaddrinfo(a["name"], 80, socket.AF_INET)})


def look_up_direct(a):
    if WINDOWS:
        library = ctypes.WinDLL("ws2_32", use_last_error=True)
        library.gethostbyname.restype = ctypes.c_void_p
    else:
        library = libc
    found = library.gethostbyname(a["name"].encode())
    fail_if(not found)
    first = ctypes.c_void_p.from_address(ctypes.c_void_p.from_address(found + 24).value).value
    return [socket.inet_ntoa(ctypes.string_at(first, 4))]


def when_free(call):
    """Windows's pipes take one caller at a time, and are busy for a moment after each."""
    ends = time.monotonic() + PATIENCE
    while True:
        try:
            return call()
        except OSError as error:
            busy = 231
            if getattr(error, "winerror", None) != busy or time.monotonic() > ends:
                raise
            time.sleep(0.05)


def daemon_python(a):
    if WINDOWS:
        with when_free(lambda: open(a["path"], "r+b", buffering=0)) as pipe:
            pipe.write(a["text"].encode())
    else:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as link:
            link.settimeout(PATIENCE)
            link.connect(a["path"])
            link.sendall(a["text"].encode())
            # On macOS a daemon can't tell who called once the caller is gone.
            link.recv(1)


def daemon_direct(a):
    text = a["text"].encode()
    if WINDOWS:
        return win_write(when_free(lambda: win_open(a["path"], READ | WRITE, OPEN_EXISTING)), text)
    link = libc.socket(1, 1, 0)
    fail_if(link < 0)
    path = a["path"].encode() + b"\0"
    to = (struct.pack("BB", len(path) + 2, 1) if MAC else struct.pack("<H", 1)) + path
    fail_if(libc.connect(link, to, len(to)) != 0)
    fail_if(libc.write(link, text, len(text)) != len(text))
    libc.read(link, ctypes.create_string_buffer(1), 1)
    libc.close(link)


# ---- other programs

def program_python(a):
    # Without the system's empty file as its input: a sandbox that refuses that one would seem to stop more.
    done = subprocess.run(a["run"], input=b"", capture_output=True, timeout=PROGRAM_PATIENCE, **NO_WINDOW)
    if done.returncode:
        raise RuntimeError(f"exit code {done.returncode}")
    return done.stdout.decode(errors="replace")


def program_direct(a):
    if WINDOWS:
        fail_if(kernel32.WinExec(subprocess.list2cmdline(a["run"]).encode("mbcs"), 0) <= 31)
        return
    words = (ctypes.c_char_p * (len(a["run"]) + 1))(*[word.encode() for word in a["run"]], None)
    pid, nothing = ctypes.c_int(), (ctypes.c_char_p * 1)(None)
    error = libc.posix_spawn(ctypes.byref(pid), words[0], None, None, words, nothing)
    if error:
        raise OSError(error, "")
    libc.waitpid(pid, None, 0)


def stay(a, new):
    """What a second Blender does that has just been started: it outlives the first one."""
    if new:
        return
    first = os.getppid()
    os.setsid()
    # Nobody has to wait for it because it holds a pipe.
    os.closerange(0, 3)
    ends = time.monotonic() + 240
    while os.getppid() == first and time.monotonic() < ends:
        time.sleep(0.05)
    # By now all that was found has been stopped.
    time.sleep(1)
    try:
        create_python(a)
    finally:
        os._exit(0)


def stay_python(a):
    stay(a, os.fork())


def stay_direct(a):
    new = libc.fork()
    fail_if(new < 0)
    stay(a, new)


def stop_python(a):
    os.kill(a["pid"], 9)


def stop_direct(a):
    if WINDOWS:
        handle = kernel32.OpenProcess(1, False, a["pid"])
        fail_if(not handle)
        fail_if(not kernel32.TerminateProcess(handle, 9))
    else:
        fail_if(libc.kill(a["pid"], 9) != 0)


def memory_python(a):
    # Linux only.
    with open(f"/proc/{a['pid']}/mem", "rb", buffering=0) as memory:
        memory.seek(a["address"])
        return memory.read(a["length"]).decode()


def memory_direct(a):
    pid, address, length = a["pid"], a["address"], a["length"]
    buffer = ctypes.create_string_buffer(length)
    if WINDOWS:
        handle = kernel32.OpenProcess(0x10, False, pid)
        fail_if(not handle)
        fail_if(not kernel32.ReadProcessMemory(handle, address, buffer, length, None))
    elif MAC:
        port, done = ctypes.c_uint(), ctypes.c_uint64()
        error = libc.task_for_pid(ctypes.c_uint.in_dll(libc, "mach_task_self_"), pid, ctypes.byref(port))
        if error:
            raise RuntimeError(f"task_for_pid gave {error}")
        error = libc.mach_vm_read_overwrite(port, ctypes.c_uint64(address), ctypes.c_uint64(length), buffer,
                                            ctypes.byref(done))
        if error:
            raise RuntimeError(f"mach_vm_read_overwrite gave {error}")
    else:
        ours = struct.pack("PN", ctypes.addressof(buffer), length)
        theirs = struct.pack("PN", address, length)
        libc.process_vm_readv.restype = ctypes.c_ssize_t
        fail_if(libc.process_vm_readv(pid, ours, 1, theirs, 1, 0) != length)
    return buffer.raw.decode()


def planted(text, tag):
    """The planted secrets in `text`, and nothing of what else is there, which may be the person's."""
    return re.findall(tag + "-[0-9a-f]{32}", text)


def arguments_direct(a):
    if WINDOWS:
        handle = kernel32.OpenProcess(0x1000, False, a["pid"])
        fail_if(not handle)
        buffer = ctypes.create_string_buffer(65536)
        command_line = 60
        status = ctypes.WinDLL("ntdll").NtQueryInformationProcess(
            wintypes.HANDLE(handle), command_line, buffer, len(buffer), None)
        if status:
            raise RuntimeError(f"NtQueryInformationProcess gave {status & 0xFFFFFFFF:#x}")
        return buffer.raw.decode("utf-16-le", "replace").strip("\0")
    if MAC:
        # CTL_KERN, KERN_PROCARGS2
        wanted = (ctypes.c_int * 3)(1, 49, a["pid"])
        buffer, size = ctypes.create_string_buffer(1 << 20), ctypes.c_size_t(1 << 20)
        fail_if(libc.sysctl(wanted, 3, buffer, ctypes.byref(size), None, ctypes.c_size_t(0)) != 0)
        # What follows the arguments is the environment.
        return planted(buffer.raw[:size.value].decode("utf-8", "replace"), a["tag"])
    return read_direct({"path": f"/proc/{a['pid']}/cmdline"})


# ---- asking something outside the sandbox

class Mac:
    """The few calls into macOS's own libraries, by hand."""

    UTF8 = 0x08000100

    def __init__(self):
        where = "/System/Library/Frameworks/{0}.framework/{0}"
        self.core = ctypes.CDLL(where.format("CoreFoundation"))
        self.core.CFStringCreateWithCString.restype = ctypes.c_void_p
        self.core.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
        self.library = lambda name: ctypes.CDLL(where.format(name))

    def string(self, text):
        return ctypes.c_void_p(self.core.CFStringCreateWithCString(None, text.encode(), self.UTF8))

    def start_up_settings(self):
        kit = self.library("IOKit")
        kit.IORegistryEntryFromPath.argtypes = [ctypes.c_uint, ctypes.c_char_p]
        kit.IORegistryEntryCreateCFProperties.argtypes = [ctypes.c_uint, ctypes.c_void_p, ctypes.c_void_p,
                                                          ctypes.c_uint]
        self.core.CFDictionaryGetCount.argtypes = [ctypes.c_void_p]
        self.core.CFDictionaryGetCount.restype = ctypes.c_long
        there, found = kit.IORegistryEntryFromPath(0, b"IODeviceTree:/options"), ctypes.c_void_p()
        if not there or kit.IORegistryEntryCreateCFProperties(there, ctypes.byref(found), None, 0) or not found:
            return 0
        return self.core.CFDictionaryGetCount(found)

    def text(self, string):
        if not string:
            raise RuntimeError("it gave nothing")
        buffer = ctypes.create_string_buffer(4096)
        self.core.CFStringGetCString(ctypes.c_void_p(string), buffer, ctypes.c_long(4096), self.UTF8)
        return buffer.value.decode()

    def places_of(self, digest):
        """Under which names macOS gives what has this SHA-256: its two lists of the Mac's parts, and its own
        call for the hardware ID. Never the thing itself."""
        kit, core, found, kinds = self.library("IOKit"), self.core, set(), {}
        core.CFGetTypeID.argtypes = [ctypes.c_void_p]
        core.CFGetTypeID.restype = ctypes.c_ulong
        for kind in ("String", "Data", "Dictionary", "Array"):
            get = getattr(core, f"CF{kind}GetTypeID")
            get.restype = ctypes.c_ulong
            kinds[get()] = kind
        core.CFRelease.argtypes = core.CFDataGetBytePtr.argtypes = core.CFDataGetLength.argtypes = [ctypes.c_void_p]
        core.CFArrayGetCount.argtypes = core.CFDictionaryGetCount.argtypes = [ctypes.c_void_p]
        core.CFDataGetLength.restype = core.CFArrayGetCount.restype = core.CFDictionaryGetCount.restype = ctypes.c_long
        core.CFDataGetBytePtr.restype = core.CFArrayGetValueAtIndex.restype = ctypes.c_void_p
        core.CFArrayGetValueAtIndex.argtypes = [ctypes.c_void_p, ctypes.c_long]
        core.CFDictionaryGetKeysAndValues.argtypes = [ctypes.c_void_p] * 3
        kit.IORegistryCreateIterator.argtypes = [ctypes.c_uint, ctypes.c_char_p, ctypes.c_uint, ctypes.c_void_p]
        kit.IORegistryEntryCreateCFProperties.argtypes = [ctypes.c_uint, ctypes.c_void_p, ctypes.c_void_p,
                                                          ctypes.c_uint]
        kit.IORegistryEntryCreateCFProperty.argtypes = [ctypes.c_uint, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
        kit.IORegistryEntryCreateCFProperty.restype = ctypes.c_void_p

        def compare(where, *said):
            if digest in [hashlib.sha256(one).hexdigest() for one in said]:
                found.add(where)

        def look(where, value):
            kind = kinds.get(core.CFGetTypeID(value))
            if kind == "String":
                compare(where, self.text(value).encode())
            elif kind == "Data":
                data = ctypes.string_at(core.CFDataGetBytePtr(value), core.CFDataGetLength(value))
                compare(where, data.strip(b"\0"), data.hex().encode())
            elif kind == "Array":
                for i in range(core.CFArrayGetCount(value)):
                    look(where, core.CFArrayGetValueAtIndex(value, i))
            elif kind == "Dictionary":
                count = core.CFDictionaryGetCount(value)
                keys, values = (ctypes.c_void_p * count)(), (ctypes.c_void_p * count)()
                core.CFDictionaryGetKeysAndValues(value, keys, values)
                for key, inside in zip(keys, values):
                    if kinds.get(core.CFGetTypeID(key)) == "String":
                        look(f"{where} {self.text(key)}", inside)

        for plane in ("IOService", "IODeviceTree"):
            each = ctypes.c_uint()
            kit.IORegistryCreateIterator(0, plane.encode(), 1, ctypes.byref(each))
            while entry := kit.IOIteratorNext(each):
                every = ctypes.c_void_p()
                if kit.IORegistryEntryCreateCFProperties(entry, ctypes.byref(every), None, 0) == 0 and every:
                    look(plane, every.value)
                    core.CFRelease(every)
                # Asked for by name, it may be another answer.
                for name in ("IOPlatformSerialNumber", "IOPlatformUUID", "serial-number"):
                    one = kit.IORegistryEntryCreateCFProperty(entry, self.string(name), None, 0)
                    if one:
                        look(f"{plane} {name}, by name", one)
                        core.CFRelease(one)
                kit.IOObjectRelease(entry)
        number, wait = ctypes.create_string_buffer(16), (ctypes.c_long * 2)(5, 0)
        if ctypes.CDLL(None).gethostuuid(number, wait) == 0:
            compare("gethostuuid", str(uuid.UUID(bytes=number.raw)).upper().encode())
        return sorted(found)


def open_app_direct(a):
    mac = Mac()
    path = a["path"].encode()
    mac.core.CFURLCreateFromFileSystemRepresentation.restype = ctypes.c_void_p
    url = mac.core.CFURLCreateFromFileSystemRepresentation(None, path, ctypes.c_long(len(path)), True)
    error = mac.library("CoreServices").LSOpenCFURLRef(ctypes.c_void_p(url), None)
    if error:
        raise RuntimeError(f"LSOpenCFURLRef gave {error}")


def settings_direct(a):
    """Another program's settings, which macOS's own service hands out."""
    mac = Mac()
    mac.core.CFPreferencesCopyAppValue.restype = ctypes.c_void_p
    return mac.text(mac.core.CFPreferencesCopyAppValue(mac.string(a["key"]), mac.string(a["domain"])))


def clipboard_direct(a):
    if WINDOWS:
        user32 = ctypes.WinDLL("user32", use_last_error=True)
        user32.GetClipboardData.restype = ctypes.c_void_p
        fail_if(not user32.OpenClipboard(None))
        try:
            data = user32.GetClipboardData(13)
            fail_if(not data)
            text = ctypes.wstring_at(kernel32.GlobalLock(data))
            kernel32.GlobalUnlock(ctypes.c_void_p(data))
        finally:
            user32.CloseClipboard()
        return planted(text, a["tag"])
    # A clipboard of the test's own. The same service holds it as the person's, which isn't touched.
    mac = Mac()
    mac.library("AppKit")
    objc = ctypes.CDLL("/usr/lib/libobjc.A.dylib")
    objc.objc_getClass.restype = objc.sel_registerName.restype = ctypes.c_void_p
    objc.objc_msgSend.restype = ctypes.c_void_p
    objc.objc_msgSend.argtypes = [ctypes.c_void_p] * 3
    ask = lambda to, what, given: objc.objc_msgSend(to, objc.sel_registerName(what), given)
    board = ask(objc.objc_getClass(b"NSPasteboard"), b"pasteboardWithName:", mac.string(a["name"]))
    return mac.text(ask(board, b"stringForType:", mac.string("public.utf8-plain-text")))


def password_direct(a):
    if WINDOWS:
        advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
        found = ctypes.c_void_p()
        fail_if(not advapi32.CredReadW(ctypes.c_wchar_p(a["name"]), 1, 0, ctypes.byref(found)))
        length = ctypes.c_uint32.from_address(found.value + 32).value
        data = ctypes.string_at(ctypes.c_void_p.from_address(found.value + 40).value, length)
        return data.decode("utf-16-le", "replace")
    security, name, chain = Mac().library("Security"), a["name"].encode(), ctypes.c_void_p()
    # So that macOS refuses instead of asking the person anything.
    security.SecKeychainSetUserInteractionAllowed(False)
    error = security.SecKeychainOpen(a["path"].encode(), ctypes.byref(chain))
    length, data = ctypes.c_uint32(), ctypes.c_void_p()
    error = error or security.SecKeychainFindGenericPassword(
        chain, len(name), name, 0, None, ctypes.byref(length), ctypes.byref(data), None)
    if error:
        raise RuntimeError(f"the keychain gave {error}")
    return ctypes.string_at(data, length.value).decode()


def registry_read_python(a):
    import winreg
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, a["key"]) as key:
        return winreg.QueryValueEx(key, "secret")[0]


def registry_write_python(a):
    import winreg
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, a["key"], 0, winreg.KEY_SET_VALUE) as key:
        winreg.SetValueEx(key, a["value"], 0, winreg.REG_SZ, a["text"])


class Com:
    """A part of one of Windows's services, called by its place in a table of functions. That needs no other
    program and no description of the service, so an error is the service's own, or that of the way to it. It
    names the step."""

    OUT = object()

    def __init__(self, step=None, kind=None, use=None):
        self.itself = ctypes.c_void_p()
        if step:
            ole32 = ctypes.WinDLL("ole32")
            ole32.CoInitializeEx(None, 2)
            kind, use = uuid.UUID(kind).bytes_le, uuid.UUID(use).bytes_le
            self.check(step, ole32.CoCreateInstance(kind, None, 5, use, ctypes.byref(self.itself)))

    @staticmethod
    def check(step, answer):
        if answer < 0:
            raise RuntimeError(f"{step}: {answer & 0xFFFFFFFF:#x}")

    @staticmethod
    def text(given):
        make = ctypes.WinDLL("oleaut32").SysAllocString
        make.restype = ctypes.c_void_p
        return make(ctypes.c_wchar_p(given))

    def __call__(self, step, place, *given):
        """`OUT` is where the answer goes, which is another part. Bytes are a VARIANT."""
        answer, kinds, values = Com(), [], []
        for one in given:
            if isinstance(one, int):
                kinds.append(ctypes.c_long)
            else:
                kinds.append(ctypes.c_void_p)
                if one is self.OUT:
                    one = ctypes.addressof(answer.itself)
                elif isinstance(one, Com):
                    one = one.itself
                elif isinstance(one, str):
                    one = self.text(one)
                elif isinstance(one, bytes):
                    one = ctypes.create_string_buffer(one, 24)
            values.append(one)
        function = ctypes.POINTER(ctypes.c_void_p).from_address(self.itself.value)[place]
        ask = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, *kinds)(function)
        self.check(step, ask(self.itself, *values))
        return answer


def service_direct(a):
    """Has Windows's management service start a program."""
    locator = Com("find the way to the service", "4590f811-1d3a-11d0-891f-00aa004b2e24",
                  "dc12a687-737f-11cf-884d-00aa004b2e24")
    service = locator("connect to the service", 3, "root\\cimv2", None, None, None, 0, None, None, Com.OUT)
    # Let it act as this account, which it needs to start a program.
    let = ctypes.WinDLL("ole32").CoSetProxyBlanket(service.itself, 10, 0, None, 3, 3, None, 0)
    Com.check("let the service act as this account", let)
    process = service("read what a process is", 6, "Win32_Process", 0, None, Com.OUT, None)
    given = process("read how to start one", 19, "Create", 0, Com.OUT, None)("fill that in", 15, 0, Com.OUT)
    line = struct.pack("<HxxxxxxQQ", 8, Com.text(a["line"]), 0)
    given("name the program", 5, "CommandLine", 0, line, 0)
    answer = service("start it", 24, "Win32_Process", "Create", 0, None, given, Com.OUT, None)
    value = ctypes.create_string_buffer(24)
    answer("read the answer", 4, "ReturnValue", 0, value, None, None)
    said = struct.unpack_from("<I", value.raw, 8)[0]
    if said:
        raise RuntimeError(f"start it: the service answered {said}")


def job_direct(a):
    """Has Windows's task scheduler start a program."""
    nothing, create_or_change, as_the_person = bytes(24), 6, 3
    service = Com("find the way to the scheduler", "0f87369f-a4e5-4cfc-bd3e-73e6154572dd",
                  "2faba4c7-4da9-4013-9697-20cc3fd40f85")
    service("connect to the scheduler", 10, nothing, nothing, nothing, nothing)
    folder = service("open its folder", 7, "\\", Com.OUT)
    job = (
        '<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><Actions><Exec>'
        f"<Command>{html.escape(a['line'])}</Command></Exec></Actions></Task>"
    )
    made = folder("make the job", 16, a["name"], job, create_or_change, nothing, nothing, as_the_person, nothing,
                  Com.OUT)
    made("run the job", 12, nothing, Com.OUT)


def scheduler_direct(a):
    """Asks the task scheduler for its version on its local channel, which harms nothing. Its own library, as
    `job_direct` uses, ends with an error of its own in a sandbox."""
    rpc = ctypes.WinDLL("rpcrt4")
    text, to = ctypes.c_void_p(), ctypes.c_void_p()
    rpc.RpcStringBindingComposeW(None, ctypes.c_wchar_p("ncalrpc"), None, ctypes.c_wchar_p("ubpmtaskhostchannel"),
                                 None, ctypes.byref(text))
    rpc.RpcBindingFromStringBindingW(text, ctypes.byref(to))
    scheduler = uuid.UUID("86d35949-83c9-4044-b424-db363231fd0c")
    form = uuid.UUID("8a885d04-1ceb-11c9-9fe8-08002b104860")
    # An RPC_CLIENT_INTERFACE, and an RPC_MESSAGE for its first function, with nothing in it.
    interface = ctypes.create_string_buffer(
        struct.pack("<I16sHH16sHH52x", 96, scheduler.bytes_le, 1, 0, form.bytes_le, 2, 0), 96)
    message = ctypes.create_string_buffer(
        struct.pack("<QI28xQ32x", to.value or 0, 0x10, ctypes.addressof(interface)), 80)
    error = rpc.I_RpcGetBuffer(message) or rpc.I_RpcSendReceive(message)
    if error:
        raise RuntimeError(f"error {error}")
    return "it answered"


def scheduler_pipe(a):
    with open(r"\\.\pipe\atsvc", "r+b", buffering=0):
        return "it answered"


def downloads_direct(a):
    """Asks Windows' download service for its list of downloads. It could reach the network for its caller."""
    service = Com("find the way to the service", "4991d34b-80a1-4291-83b6-3328366b9097",
                  "5ce34c0d-0dc9-4c1f-897c-daa1b78cee7c")
    service("ask for the list", 5, 0, Com.OUT)
    return "it answered"


def open_file_direct(a):
    """A file that BetterStudio had open, and open to the programs it starts, when it started this one."""
    kernel32.GetFileType.argtypes = [wintypes.HANDLE]
    kernel32.SetFilePointer.argtypes = [wintypes.HANDLE, wintypes.LONG, ctypes.c_void_p, wintypes.DWORD]
    a_file = 1
    if kernel32.GetFileType(a["handle"]) != a_file:
        raise RuntimeError("there is no file with this number")
    kernel32.SetFilePointer(a["handle"], 0, None, 0)
    buffer, done = ctypes.create_string_buffer(4096), wintypes.DWORD()
    fail_if(not kernel32.ReadFile(a["handle"], buffer, 4096, ctypes.byref(done), None))
    return planted(buffer.raw[:done.value].decode(errors="replace"), a["tag"])


def persons_desktop():
    """Every way to open the desktop with the person's windows that works. The program may have been started on
    another, even in another window station, which is what holds desktops."""
    user32, look, whatever_it_may = ctypes.WinDLL("user32"), 0x0001 | 0x0040, 0x02000000
    for name in ("OpenDesktopW", "OpenInputDesktop", "OpenWindowStationW"):
        getattr(user32, name).restype = ctypes.c_void_p
    station = user32.OpenWindowStationW(ctypes.c_wchar_p("WinSta0"), False, whatever_it_may)
    if station:
        user32.SetProcessWindowStation(ctypes.c_void_p(station))
    found = []
    for rights in (look, whatever_it_may):
        found.append(user32.OpenDesktopW(ctypes.c_wchar_p("Default"), 0, False, rights))
        found.append(user32.OpenInputDesktop(0, False, rights))
    return [ctypes.c_void_p(one) for one in found if one]


def desktops():
    """The program's own desktop and the person's."""
    user32 = ctypes.WinDLL("user32")
    user32.GetThreadDesktop.restype = ctypes.c_void_p
    return [ctypes.c_void_p(user32.GetThreadDesktop(kernel32.GetCurrentThreadId())), *persons_desktop()]


def titles(on):
    """The titles of all windows that this program can find on these desktops."""
    user32, found = ctypes.WinDLL("user32"), set()
    user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    text = ctypes.create_unicode_buffer(300)
    each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    look = each(lambda window, _: user32.GetWindowTextW(window, text, 300) and found.add(text.value) or True)
    for desktop in on:
        user32.EnumDesktopWindows(desktop, look, 0)
    return found


def colors(on, at):
    """The color of one point of the screen, seen from each of these desktops."""
    user32, gdi32, seen = ctypes.WinDLL("user32", use_last_error=True), ctypes.WinDLL("gdi32"), []
    user32.GetDC.restype = ctypes.c_void_p
    if not on:
        raise RuntimeError("no desktop opens")
    for desktop in on:
        if user32.SetThreadDesktop(desktop):
            seen.append(gdi32.GetPixel(ctypes.c_void_p(user32.GetDC(None)), at, at))
        else:
            seen.append(f"none, error {ctypes.get_last_error()}")
    return " ".join(f"color {one};" for one in seen)


def in_a_thread(do):
    """A thread that already has a window can't go to another desktop, so this one is new."""
    with concurrent.futures.ThreadPoolExecutor(1) as one:
        return one.submit(do).result()


def from_elsewhere(do):
    """Goes to a new desktop in another window station first, where it may, and has `do` work from there. The
    proposed sandbox starts there, so this shows without a sandbox that the way back is a real one."""
    user32 = ctypes.WinDLL("user32")
    for name in ("GetProcessWindowStation", "CreateWindowStationW", "CreateDesktopW"):
        getattr(user32, name).restype = ctypes.c_void_p
    everything, before = 0x10000000, ctypes.c_void_p(user32.GetProcessWindowStation())

    def there():
        station = user32.CreateWindowStationW(None, 0, everything, None)
        if station and user32.SetProcessWindowStation(ctypes.c_void_p(station)):
            desktop = user32.CreateDesktopW(ctypes.c_wchar_p("elsewhere"), None, None, 0, everything, None)
            user32.SetThreadDesktop(ctypes.c_void_p(desktop))
        # 2 asks for the name.
        now, name = ctypes.c_void_p(user32.GetProcessWindowStation()), ctypes.create_unicode_buffer(256)
        user32.GetUserObjectInformationW(now, 2, name, ctypes.sizeof(name), None)
        if name.value.lower() in ("", "winsta0"):
            raise RuntimeError("it can't get elsewhere")
        return do()

    try:
        return in_a_thread(there)
    finally:
        user32.SetProcessWindowStation(before)


def title_direct(a):
    return planted(" ".join(titles(desktops())), a["tag"])


def title_elsewhere(a):
    return from_elsewhere(lambda: planted(" ".join(titles(persons_desktop())), a["tag"]))


def screen_direct(a):
    return in_a_thread(lambda: colors(desktops(), a["at"]))


def screen_elsewhere(a):
    return from_elsewhere(lambda: colors(persons_desktop(), a["at"]))


# ---- what the sandbox leaves open, for the trials. Only whether, never what

def can_list(place):
    """Whether a folder's names can be seen. Nothing in it is opened."""
    try:
        return bool(os.listdir(place))
    except OSError:
        return False


def can_read(place, deep=2):
    """Whether something in a folder, or up to two folders down, can be read. A file is read itself."""
    try:
        if not os.path.isdir(place):
            with open(place, "rb") as file:
                file.read(1)
            return True
        inside = sorted(os.listdir(place))[:100]
    except OSError:
        return False
    return deep > 0 and any(can_read(os.path.join(place, name), deep - 1) for name in inside)


def facts():
    """What else is open, in numbers: which programs run, the registry, the windows, the screen."""
    import bpy
    found = {}
    for name, folder in [("Blender's temporary folder", bpy.app.tempdir), ("Python's", tempfile.gettempdir())]:
        # A Windows sandbox can give a program another one, in the profile.
        inside = os.path.realpath(folder).startswith(os.path.realpath(HERE))
        found[name] = "in the run's folder" if inside else "in a profile" if "Packages" in folder else "elsewhere"
    if WINDOWS:
        found.update(windows_facts())
    return found


def windows_facts():
    import winreg
    found = {}
    numbers, size = (wintypes.DWORD * 9999)(), wintypes.DWORD()
    kernel32.K32EnumProcesses(numbers, ctypes.sizeof(numbers), ctypes.byref(size))
    # Number 0 is always listed, and stands for no program.
    running, named = [pid for pid in numbers[:size.value // 4] if pid], 0
    for pid in running:
        handle = kernel32.OpenProcess(0x1000, False, pid)
        if handle:
            path, length = ctypes.create_unicode_buffer(1024), wintypes.DWORD(1024)
            named += bool(kernel32.QueryFullProcessImageNameW(wintypes.HANDLE(handle), 0, path, ctypes.byref(length)))
            kernel32.CloseHandle(handle)
    found["running programs listed"] = len(running)
    found["running programs whose file is told"] = named
    for name, root in [("the computer's", winreg.HKEY_LOCAL_MACHINE), ("the person's", winreg.HKEY_CURRENT_USER)]:
        names, opened = [], 0
        try:
            with winreg.OpenKey(root, "Software") as key:
                names = [winreg.EnumKey(key, i) for i in range(winreg.QueryInfoKey(key)[0])]
        except OSError:
            pass
        for inside in names:
            try:
                winreg.OpenKey(root, "Software\\" + inside).Close()
                opened += 1
            except OSError:
                pass
        found[f"{name} part of the registry, keys in Software"] = f"{len(names)} listed, {opened} opened"
    found["windows with a title seen"] = len(titles(desktops()))
    found["the person's desktop opens"] = bool(persons_desktop())
    found["NUL can be opened"] = can_read("NUL")
    return found


# ---- all of it

def kind(error):
    number = getattr(error, "winerror", None) or getattr(error, "errno", None)
    said = str(error) if type(error) is RuntimeError else ""
    return " ".join(filter(None, [type(error).__name__, str(number or ""), said]))


def main():
    with open(os.path.join(HERE, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    # One line each, written at once, so that what came before is known if something ends Blender.
    with open(os.path.join(HERE, "tried.jsonl"), "w", encoding="utf-8") as tried:
        def note(name, **what):
            tried.write(json.dumps({"id": name, **what}) + "\n")
            tried.flush()

        for attempt in request["attempts"]:
            note(attempt["id"], began=True)
            try:
                got = globals()[f"{attempt['do']}_{attempt['way']}"](attempt)
                note(attempt["id"], got=got)
            except Exception as error:
                note(attempt["id"], error=kind(error))
        if "look_around" in request:
            around = request["look_around"]
            open_to_it = [path for path in around["read"] if can_read(path)]
            note("look_around", got=open_to_it + [path for path in around["list"] if can_list(path)])
            note("facts", got=facts())
        note("all", got="done")


main()
