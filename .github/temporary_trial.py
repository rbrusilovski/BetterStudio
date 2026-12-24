"""TEMPORARY: which of the profile's allowances Blender needs. Usage: temporary_trial.py <blender>"""
import os, subprocess, sys, tempfile, time

program = os.path.realpath(sys.argv[1])
sb = open("toolkit/src/blender/sandbox/macos.sb").read()
fixture = open("fixtures/blender/nested_parents.blend", "rb").read()
SCRIPT = """
import bpy, os, sys
os.chdir(os.path.dirname(os.path.abspath(__file__)))
bpy.ops.wm.open_mainfile(filepath=os.path.abspath("0.blend"))
bpy.context.evaluated_depsgraph_get()
for name, do in [
    ("write", lambda: open("a", "w").write("x")),
    ("write again", lambda: open("a", "w").write("y")),
    ("rename", lambda: os.rename("a", "b")),
    ("mkdir", lambda: os.mkdir("c")),
    ("rmdir", lambda: os.rmdir("c")),
    ("remove", lambda: os.remove("b")),
    ("chmod", lambda: (open("d", "w").close(), os.chmod("d", 0))),
    ("chflags", lambda: os.chflags(os.path.abspath("0.blend"), 2)),
]:
    try:
        do(); print("DID", name)
    except OSError as err:
        print("NOT", name, err.errno)
print("DONE", len(bpy.data.objects))
"""
RUN = "(allow file-read* file-write-create file-write-data file-write-unlink (subpath (param \"RUN\")))"
def out(text, by=""):
    assert sb.count(text) == 1, text
    return sb.replace(text, by)
kinds = {
    "as it is": sb,
    "as it is, again": sb,
    "all writes": out(RUN, "(allow file-read* file-write* (subpath (param \"RUN\")))"),
    "no file-write-create": out(RUN, RUN.replace(" file-write-create", "")),
    "no file-write-data": out(RUN, RUN.replace(" file-write-data", "")),
    "no file-write-unlink": out(RUN, RUN.replace(" file-write-unlink", "")),
    "with /var and /tmp": sb + '\n(allow file-read-metadata (literal "/var") (literal "/tmp"))',
    "no folders above RUN": out(' (path-ancestors (param "RUN"))'),
    "no folders above APP": out(' (path-ancestors (param "APP"))'),
}
for name, profile in kinds.items():
    with tempfile.TemporaryDirectory(prefix="betterstudio-") as run:
        run = os.path.realpath(run)
        open(run + "/0.blend", "wb").write(fixture)
        open(run + "/s.py", "w").write(SCRIPT)
        os.mkdir(run + "/temp"); os.mkdir(run + "/user")
        env = {k: v for k, v in os.environ.items() if k in ("HOME", "USER", "LOGNAME", "LANG", "PATH")}
        env |= {k: run + "/temp" for k in ("TMPDIR", "TEMP", "TMP")}
        env["BLENDER_USER_RESOURCES"] = run + "/user"
        app = os.path.dirname(os.path.dirname(program))
        words = ["/usr/bin/sandbox-exec", "-p", profile, "-D", "PROGRAM=" + program, "-D", "APP=" + app,
                 "-D", "RUN=" + run, program, "--background", "--factory-startup", "--disable-autoexec",
                 "--offline-mode", "--python-exit-code", "1", "--python", run + "/s.py"]
        began = time.time()
        ran = subprocess.run(words, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120)
        lines = [l for l in ran.stdout.splitlines() if l.startswith(("DID", "NOT", "DONE"))]
        print(f"## {name}: code {ran.returncode}, {time.time() - began:.1f} s, {'; '.join(lines)}")
        if not lines or not lines[-1].startswith("DONE") or ran.stderr:
            print("   out:", ran.stdout[-600:]); print("   err:", ran.stderr[-900:])
        subprocess.run(["chflags", "-R", "nouchg", run]); subprocess.run(["chmod", "-R", "u+rwx", run])
    if name == "as it is, again":
        time.sleep(2)
        log = subprocess.run(["/usr/bin/log", "show", "--last", "1m", "--style", "compact", "--predicate",
                              'sender == "Sandbox" AND eventMessage CONTAINS "Blender"'], capture_output=True, text=True).stdout
        seen = sorted({" ".join(l.split(") ", 1)[-1].split()) for l in log.splitlines() if "deny" in l})
        print("## what macOS says it refused:", *seen[:60], sep="\n     ")
