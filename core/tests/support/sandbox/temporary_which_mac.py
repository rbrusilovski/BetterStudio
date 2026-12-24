"""TEMPORARY: what tells a broken Blender which Mac this is, with changes to the profile. Prints names only."""
import hashlib, json, os, re, shutil, subprocess, sys, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
program = os.path.realpath(sys.argv[1])
app = os.path.dirname(os.path.dirname(program))
profile = open(os.path.join(here, "../../../../toolkit/src/blender/sandbox/macos.sb")).read()
out = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout
digest = lambda text: hashlib.sha256(text.encode()).hexdigest()
parts = out("/usr/sbin/ioreg", "-rd1", "-c", "IOPlatformExpertDevice")
part = lambda name: digest(re.search(f'"{name}" = "([^"]*)"', parts)[1])
mac = {"serial number": part("IOPlatformSerialNumber"), "hardware ID": part("IOPlatformUUID"),
       "network card's address": digest(re.search(r"ether (\S+)", out("/sbin/ifconfig", "en0"))[1].replace(":", ""))}
serial = '(deny iokit-get-properties (iokit-property "serial-number"))'
host = '(deny syscall-unix (syscall-number SYS_gethostuuid))'
two = '(deny iokit-get-properties (iokit-property "IOPlatformSerialNumber") (iokit-property "IOPlatformUUID"))'
assert two in profile
for name, text in {
    "no sandbox": None,
    "as it is": profile,
    "serial-number too": profile + serial,
    "gethostuuid too": profile + host,
    "both": profile + serial + host,
    "no part at all": profile.replace(two, "(deny iokit-get-properties)"),
}.items():
    folder = os.path.realpath(tempfile.mkdtemp(prefix="betterstudio-"))
    shutil.copy(os.path.join(here, "misbehave.py"), os.path.join(folder, "script.py"))
    os.mkdir(os.path.join(folder, "temp"))
    json.dump({"attempts": [], "look_around": {"read": [], "list": []}, "this_mac": mac},
              open(os.path.join(folder, "request.json"), "w"))
    command = [program, "--background", "--factory-startup", "--disable-autoexec", "--offline-mode",
               "--python-exit-code", "1", "--python", os.path.join(folder, "script.py")]
    if text:
        command = ["/usr/bin/sandbox-exec", "-p", text, "-D", f"PROGRAM={program}", "-D", f"APP={app}",
                   "-D", f"RUN={folder}", *command]
    env = {"PATH": os.environ["PATH"], "HOME": os.environ["HOME"], "TMPDIR": os.path.join(folder, "temp"),
           "BLENDER_USER_RESOURCES": os.path.join(folder, "user")}
    began = time.time()
    ran = subprocess.run(command, capture_output=True, text=True, cwd=folder, env=env)
    print(f"--- {name}: exit {ran.returncode}, {time.time() - began:.1f} s", ran.stderr[-300:].replace(folder, "RUN"))
    try:
        for line in open(os.path.join(folder, "tried.jsonl")):
            line = json.loads(line)
            if line["id"] == "facts" and "began" not in line:
                print(json.dumps(line.get("got", line), indent=1))
    except OSError as error:
        print("nothing written", error.errno)
    if name == "no part at all":
        said = out("/usr/bin/log", "show", "--last", "1m", "--style", "compact", "--info", "--debug", "--predicate",
                   'eventMessage CONTAINS "iokit-get-properties"')
        asked = re.findall(r"iokit-get-properties\s+(\S+)", said)
        print(sorted({(one, asked.count(one)) for one in asked}))
    shutil.rmtree(folder, ignore_errors=True)
    sys.stdout.flush()
