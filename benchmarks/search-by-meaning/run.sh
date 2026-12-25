#!/bin/sh
# Asks both sides every line of a file: run.sh <new work folder> <model folder> <questions.txt>
# Needs BETTERSTUDIO_KNOWLEDGE_DIR with a fetched snapshot. The work folder then holds Roblox's
# text and numbers made from it: keep it outside every repository and delete it afterwards.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
content=3bc8a0e8d64f6bf4ab70826c43fa6c7c04a3f33658083934d955fab0c78fde33
# Passages or numbers of an earlier run would be used without a word.
if [ -e "$1" ] && [ -n "$(ls -A "$1")" ]; then
    echo "$1 isn't empty: give a new folder" >&2
    exit 1
fi
mkdir -p "$1"
echo "commit $(git -C "$here" rev-parse HEAD), changed files: $(git -C "$here" status --porcelain | wc -l)"
echo "processor $(uname -m), $(sed -n 's/^model name[^:]*: //p' /proc/cpuinfo | head -n 1)"
unset CARGO_TARGET_DIR
(cd "$here/../.." && cargo build --quiet --release --locked -p betterstudio-knowledge --example trial)
BETTERSTUDIO_TRIAL=$1 "$here/../../target/release/examples/trial" < "$3" > "$1/word-answers.jsonl"
if grep -qv "\"content_id\":\"$content\"" "$1/word-answers.jsonl"; then
    echo "that isn't the snapshot that was fixed" >&2
    exit 1
fi
echo "snapshot $content, new work folder"
python3 "$here/candidate.py" "$1" "$2" "$3"
