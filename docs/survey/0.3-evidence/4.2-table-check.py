# Usage: python3 -I 4.2-table-check.py docs/survey/0.3-build-vs-reuse.md
# Checks every requirement row has a non-empty Built-in cell that starts with Yes/No/Partly/Unknown
# and a non-empty Built-in evidence cell that cites [0.2], [0.2 doc], [schemas], [docs], [RO] or "not tested".
import re, sys, datetime
lines = open(sys.argv[1]).read().split("\n")
hdr = next(l for l in lines if l.startswith("| ID | Requirement |"))
cols = [c.strip() for c in hdr.strip("|").split("|")]
bi, ev = cols.index("Built-in Studio MCP"), cols.index("Built-in evidence")
print("# 4.2 table check, run", datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"))
print("# columns:", cols)
rows = [l for l in lines if re.match(r"^\| R\d\d \|", l)]
fail = 0
for r in rows:
    c = [x.strip() for x in re.split(r"(?<!\\)\|", r.strip().strip("|"))]
    a, e = c[bi], c[ev]
    ok_a = bool(re.match(r"^\*\*(Yes|No|Partly|Unknown)\b", a))
    ok_e = bool(e) and bool(re.search(r"\[0\.2\]|\[0\.2 doc\]|\[schemas\]|\[docs\]|\[RO\]|not tested", e, re.I))
    status = "PASS" if (ok_a and ok_e and len(c) == len(cols)) else "FAIL"
    fail |= status == "FAIL"
    ans = re.match(r"^\*\*([A-Za-z]+)", a).group(1) if ok_a else "?"
    refs = ",".join(sorted(set(re.findall(r"\[0\.2(?: doc)?\]|\[schemas\]|\[docs\]|\[RO\]", e)))) or "-"
    nt = " +not-tested" if "not tested" in e.lower() else ""
    print(f"{status} {c[0]} answer={ans} evidence_refs={refs}{nt} cells={len(c)}")
print(f"rows={len(rows)}")
print("RESULT:", "PASS" if not fail and len(rows) == 30 else "FAIL")
