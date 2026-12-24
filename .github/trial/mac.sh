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
     "$PROGRAM" --background --factory-startup --disable-autoexec --offline-mode --python-exit-code 1 --python $R/script.py > $R/out 2>&1; echo "exit $?"; grep GOT $R/out || tail -c 400 $R/out )
  sleep 4; sudo log show --start "$S" --style compact --info --debug --predicate 'eventMessage CONTAINS "deny("' | grep -i "blender\|sandbox-exec" | grep -o 'deny(.*' | grep "process\|proc\|signal\|exec" | sort | uniq -c | sort -rn | head -12
}
try "plain" "$PROF
(deny process-info*)"
try "pidinfo" "$PROF
(deny process-info-pidinfo)"
try "all but its own" "$PROF
(deny process-info*)
(allow process-info* (target self))"
try "others" "$PROF
(deny process-info* (target others))"
try "pidinfo, others" "$PROF
(deny process-info-pidinfo (target others))"
try "pidinfo but its own" "$PROF
(deny process-info-pidinfo)
(allow process-info-pidinfo (target self))"
try "first" "$(sed 's/^(deny default)/(deny default)\n(deny process-info*)\n(allow process-info* (target self))/' $F)"
try "listpids" "$PROF
(deny process-info-listpids)"
try "names" "$PROF
(deny process-info-foo)"
kill $VICTIM
