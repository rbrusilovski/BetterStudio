#!/bin/sh
# Asks both sides every line of a file: run.sh <new work folder> <model folder> <questions.txt>
# Needs BETTERSTUDIO_KNOWLEDGE_DIR with a fetched snapshot. The work folder then holds Roblox's
# text and numbers made from it: keep it outside every repository and delete it afterwards.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
rm -f "$1/word-hits.jsonl" "$1/word-answers.jsonl" "$1/sides.jsonl"
(cd "$here/../.." && cargo build --quiet --release --locked -p betterstudio-knowledge --example trial)
BETTERSTUDIO_TRIAL=$1 "$here/../../target/release/examples/trial" < "$3" > "$1/word-answers.jsonl"
python3 "$here/candidate.py" "$1" "$2" "$3"
