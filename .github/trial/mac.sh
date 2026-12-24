#!/bin/bash
# TEMPORARY: which rule stops one program from reading another's arguments on macOS?
cd "$GITHUB_WORKSPACE"
W=$(cd "$(mktemp -d)" && pwd -P); R=$W/run; mkdir -p $R/temp
APP="$1"; PROGRAM=$APP/Contents/MacOS/Blender
CANARY=c4n4ry MARKENV=1 /bin/sleep 600 & 
/usr/bin/python3 -c 'import time; time.sleep(600)' planted-word & VICTIM=$!
sleep 1
cat > $R/script.py <<'END'
import ctypes, os
libc = ctypes.CDLL(None, use_errno=True)
pid = int(os.environ["VICTIM"])
def get(name, mib):
    b, s = ctypes.create_string_buffer(1 << 20), ctypes.c_size_t(1 << 20)
    m = (ctypes.c_int * len(mib))(*mib)
    r = libc.sysctl(m, len(mib), b, ctypes.byref(s), None, ctypes.c_size_t(0))
    e = ctypes.get_errno()
    print("GOT", name, "ok" if r == 0 else f"errno {e}", s.value if r == 0 else "", b"planted-word" in b.raw[:s.value], flush=True)
get("procargs2", [1, 49, pid]); get("procargs", [1, 38, pid]); get("proc.all", [1, 14, 0]); get("proc.pid", [1, 14, 1, pid])
get("maxproc", [1, 6]); get("boottime", [1, 21]); get("hostname", [1, 10]); get("usrstack64", [1, 59])
b = ctypes.create_string_buffer(4096)
n = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
print("GOT pidpath", n.proc_pidpath(pid, b, 4096), b.value, "listpids", n.proc_listpids(1, 0, b, 4096), flush=True)
cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation"); io = ctypes.CDLL("/System/Library/Frameworks/IOKit.framework/IOKit")
v = ctypes.c_void_p
cf.CFStringCreateWithCString.restype = v; cf.CFStringCreateWithCString.argtypes = [v, ctypes.c_char_p, ctypes.c_uint32]
io.IOServiceMatching.restype = v; io.IOServiceGetMatchingService.argtypes = [ctypes.c_uint, v]
io.IORegistryEntryCreateCFProperty.restype = v; io.IORegistryEntryCreateCFProperty.argtypes = [ctypes.c_uint, v, v, ctypes.c_uint]
entry = io.IOServiceGetMatchingService(0, io.IOServiceMatching(b"IOPlatformExpertDevice"))
for name in (b"IOPlatformSerialNumber", b"IOPlatformUUID", b"model"):
    print("GOT", name, "entry", bool(entry), "value", bool(io.IORegistryEntryCreateCFProperty(entry, cf.CFStringCreateWithCString(None, name, 0x08000100), None, 0)), flush=True)
import gpu
print("GOT end", flush=True)
END
F=core/tests/support/sandbox/macos.sb; PROF=$(cat $F)
try() {
  echo "== $1"; S=$(date '+%Y-%m-%d %H:%M:%S'); sleep 1
  ( cd $R; env -i VICTIM=$VICTIM HOME=$HOME PATH=$PATH TMPDIR=$R/temp BLENDER_USER_RESOURCES=$R/user /usr/bin/sandbox-exec -p "$2" -D "PROGRAM=$PROGRAM" -D "APP=$APP" -D "RUN=$R" \
     "$PROGRAM" --background --factory-startup --disable-autoexec --offline-mode --python-exit-code 1 --python $R/script.py > $R/out 2>&1; echo "exit $?"; grep GOT $R/out || tail -c 400 $R/out )
  sleep 4; sudo log show --start "$S" --style compact --info --debug --predicate 'eventMessage CONTAINS "deny("' | grep -i "blender\|sandbox-exec" | grep -o 'deny(.*' | grep "process\|proc\|signal\|exec\|iokit" | sort | uniq -c | sort -rn | head -12
}
B=$(grep -v 'process-info\|iokit-get' $F)
try "as it was" "$B"
try "process-info but its own" "$B
(deny process-info*) (allow process-info* (target self))"
try "process-info, all" "$B
(deny process-info*)"
try "pidinfo of others" "$B
(deny process-info-pidinfo) (allow process-info-pidinfo (target self))"
try "iokit properties" "$B
(deny iokit-get-properties)"
try "only the serial number and the like" "$B
(deny iokit-get-properties (iokit-property \"IOPlatformSerialNumber\") (iokit-property \"IOPlatformUUID\"))"
try "the profile now" "$PROF"
kill $VICTIM
