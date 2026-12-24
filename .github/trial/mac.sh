#!/bin/bash
# TEMPORARY: what does Blender need on macOS?
APP=/Applications/Blender.app; PROGRAM=$APP/Contents/MacOS/Blender
cd "$GITHUB_WORKSPACE"
for f in system.sb dyld-support.sb; do echo "=== $f"; cat /System/Library/Sandbox/Profiles/$f; done
W=$(cd "$(mktemp -d)" && pwd -P)
BASE='(version 1)(deny default)
(allow process-exec (literal (param "PROGRAM")))
(allow file-read* file-map-executable (subpath (param "APP")) (subpath "/System/Library") (subpath "/usr/lib"))
(allow file-read* file-write* (subpath (param "RUN")))
(allow file-read* (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-write-data (literal "/dev/null"))'
N=0
try() { # name, profile
  N=$((N+1)); R=$W/run$N; mkdir -p $R/temp
  cp toolkit/src/blender/mesh_inspect.py $R/script.py; cp fixtures/blender/nested_parents.blend $R/0.blend
  echo "{\"file\":\"$R/0.blend\",\"scene\":null,\"objects\":null,\"uv_coordinates\":true,\"most_bytes\":100000000}" > $R/request.json
  ( cd $R; env -i HOME=$HOME PATH=$PATH TMPDIR=$R/temp BLENDER_USER_RESOURCES=$R/user /usr/bin/sandbox-exec -p "$2" -D PROGRAM=$PROGRAM -D APP=$APP -D RUN=$R \
     $PROGRAM --background --factory-startup --disable-autoexec --offline-mode --python-exit-code 1 --python $R/script.py > $R/out 2>&1; echo $? > $R/code ) & 
  P=$!; ( sleep 40; pkill -9 -P $P ) 2>/dev/null & K=$!; wait $P 2>/dev/null; kill $K 2>/dev/null
  if grep -q '"found"' $R/result.json 2>/dev/null; then OK=yes; else OK=no; fi
  echo "TRY $1: $OK code $(cat $R/code 2>/dev/null) $(tail -c 300 $R/out | tr '\n' '|')"
}
since() { S=$(date '+%Y-%m-%d %H:%M:%S'); sleep 1; }
said() { sleep 4; sudo log show --start "$S" --style compact --info --debug --predicate 'eventMessage CONTAINS "Blender("' | grep -o 'Blender([0-9]*) .*' | sed -E 's/Blender\([0-9]+\)/B/; s#/private/var/folders/[^ ]*/run[0-9]+#RUN#' | sort | uniq -c | sort -rn | head -${1:-120}; }
since; try "report everything" '(version 1)(allow (with report) default)'; echo "--- all it does"; said 400
since; try "base" "$BASE"; echo "--- base refused"; said 40
C=("(allow sysctl-read)" "(allow mach-lookup)" "(allow iokit-open*)" "(allow iokit-get-properties)" "(allow file-read-metadata)" "(allow file-read* (literal \"/\"))" "(allow file-read* (subpath \"/System/Volumes/Preboot/Cryptexes\") (subpath \"/System/Cryptexes\") (subpath \"/private/var/db/dyld\"))" "(allow process-info*)" "(allow ipc-posix-shm*)" "(allow user-preference-read)" "(allow signal (target self))" "(allow system-info)" "(allow file-ioctl)" "(allow system-mac-syscall)" "(allow file-read* (subpath \"/Library\") (subpath \"/private/etc\") (subpath \"/usr/share\") (subpath \"/private/var/db/timezone\"))" "(allow mach-register)" "(allow system-fsctl)" "(allow file-read* (subpath \"/dev\"))" "(allow syscall*)" "(allow mach*)")
LEFT=("${C[@]}")
since; try "base and all classes" "$BASE $(printf '%s\n' "${LEFT[@]}")"; said 60
if [ $OK = yes ]; then
  for c in "${C[@]}"; do
    REST=(); for l in "${LEFT[@]}"; do [ "$l" = "$c" ] || REST+=("$l"); done
    try "without $c" "$BASE $(printf '%s\n' "${REST[@]}")"
    [ $OK = yes ] && LEFT=("${REST[@]}")
  done
  echo "NEEDED:"; printf '%s\n' "${LEFT[@]}"
  since; try "only the needed" "$BASE $(printf '%s\n' "${LEFT[@]}")"; said 80
fi
