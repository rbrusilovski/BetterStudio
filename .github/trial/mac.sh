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
END
F=core/tests/support/sandbox/macos.sb; PROF=$(cat $F)
try() {
  echo "== $1"; S=$(date '+%Y-%m-%d %H:%M:%S'); sleep 1
  ( cd $R; env -i VICTIM=$VICTIM HOME=$HOME PATH=$PATH TMPDIR=$R/temp BLENDER_USER_RESOURCES=$R/user /usr/bin/sandbox-exec -p "$2" -D "PROGRAM=$PROGRAM" -D "APP=$APP" -D "RUN=$R" \
     "$PROGRAM" --background --factory-startup --disable-autoexec --offline-mode --python-exit-code 1 --python $R/script.py 2>&1 | grep "GOT\|rror" )
  sleep 4; sudo log show --start "$S" --style compact --info --debug --predicate 'eventMessage CONTAINS "Blender("' | grep -o 'Blender([0-9]*) .*' | sed -E 's/Blender\([0-9]+\)/B/' | grep "sysctl\|process" | sort | uniq -c | sort -rn | head -40
}
try "the profile" "$PROF"
try "sysctl allowed, reported" "$PROF
(allow (with report) sysctl-read)"
try "process-info denied by name" "$PROF
(deny (with report) process-info*)"
try "process-info denied, but its own" "$PROF
(deny process-info* (with report)) (allow process-info* (target self))"
try "kern.proc denied by name" "$PROF
(deny sysctl-read (sysctl-name-prefix \"kern.proc\"))"
try "sysctl names only: no hostname" "$(grep -v 'kern.hostname")' $F)"
try "no kern.os prefix" "$(sed 's/(sysctl-name-prefix "kern.os")/(sysctl-name "kern.ostype") (sysctl-name "kern.osrelease") (sysctl-name "kern.osproductversion")/' $F)"
try "all sysctl refused" "$PROF
(deny sysctl*)"
kill $VICTIM
