#!/bin/bash
# TEMPORARY: what does Blender need on macOS?
cd "$GITHUB_WORKSPACE"
W=$(cd "$(mktemp -d)" && pwd -P)
N=0
try() { # name, profile
  N=$((N+1)); R=$W/run$N; mkdir -p $R/temp
  cp toolkit/src/blender/mesh_inspect.py $R/script.py; cp fixtures/blender/nested_parents.blend $R/0.blend
  echo "{\"file\":\"$R/0.blend\",\"scene\":null,\"objects\":null,\"uv_coordinates\":true,\"most_bytes\":100000000}" > $R/request.json
  ( cd $R; env -i HOME=$HOME PATH=$PATH TMPDIR=$R/temp BLENDER_USER_RESOURCES=$R/user /usr/bin/sandbox-exec -p "$2" -D "PROGRAM=$PROGRAM" -D "APP=$APP" -D "RUN=$R" \
     "$PROGRAM" --background --factory-startup --disable-autoexec --offline-mode --python-exit-code 1 --python $R/script.py > $R/out 2>&1; echo $? > $R/code ) & 
  P=$!; ( sleep 40; pkill -9 -P $P ) 2>/dev/null & K=$!; wait $P 2>/dev/null; kill $K 2>/dev/null
  if grep -q '"found"' $R/result.json 2>/dev/null; then OK=yes; else OK=no; fi
  echo "TRY $1: $OK code $(cat $R/code 2>/dev/null) $(tail -c 300 $R/out | tr '\n' '|')"
}
since() { S=$(date '+%Y-%m-%d %H:%M:%S'); sleep 1; }
said() { sleep 4; sudo log show --start "$S" --style compact --info --debug --predicate 'eventMessage CONTAINS "Blender("' | grep -o 'Blender([0-9]*) .*' | sed -E 's/Blender\([0-9]+\)/B/; s#/private/var/folders/[^ ]*/run[0-9]+#RUN#' | sort | uniq -c | sort -rn | head -${1:-120}; }

APP="$1"; PROGRAM=$APP/Contents/MacOS/Blender
F=core/tests/support/sandbox/macos.sb
PROF=$(cat $F)
since; try "the profile" "$PROF"; said 150
since; try "all sysctl reported" "$PROF
(allow (with report) sysctl-read)"; said 400 | grep -i sysctl
since; try "all iokit reported" "$PROF
(allow (with report) iokit*)"; said 400 | grep -i iokit
since; try "all of both, reported" "$PROF
(allow (with report) sysctl-read) (allow (with report) iokit*)"; said 400 | grep -i "iokit\|sysctl"
Q=$(grep -v path-ancestors $F)
try "without path-ancestors" "$Q"
try "without devices" "$(grep -v /dev/ $F)"
try "without iokit" "$(python3 -c "s=open('$F').read(); print(s[:s.index('(allow iokit')])")"
since; try "sysctl, only hw" "$(python3 -c "s=open('$F').read(); a=s.index('    (sysctl-name-prefix \"kern.os\")'); b=s.index('; Open the graphics'); print(s[:a]+')'+s[b:])")"; said 30
try "without bootargs and lockdown" "$(grep -v 'bootargs\|lockdown' $F | sed 's/(sysctl-name "kern.version")/(sysctl-name "kern.version"))/')"
try "without /tmp" "$(grep -v '(literal "/tmp")' $F)"
try "without a readable root" "$(grep -v '(allow file-read\* (literal "/"))' $F)"
try "without GPU classes but the VM's" "$(grep -v 'AGXDevice' $F)"
try "without IOSurface" "$(grep -v 'IOSurfaceRoot' $F)"
