"""TEMPORARY: do browsers work while BetterStudio holds the hidden window station?"""
import base64, ctypes, http.server, json, os, re, shutil, subprocess, sys, tempfile, threading, time, urllib.request
from ctypes import wintypes

EXE, MODE = sys.argv[1], sys.argv[2]
SWITCH = r"C:\Users\Public\station.txt"
PAGE = b"""<!doctype html><title>x</title><canvas id=c width=50 height=50></canvas><canvas id=g></canvas>
<iframe id=f src="http://127.0.0.1:%d/frame"></iframe><select><option>a</select><script>
const r={};window.r=r;
const c=document.getElementById('c').getContext('2d');c.fillStyle='#0a0';c.fillRect(0,0,50,50);
r.canvas=Array.from(c.getImageData(5,5,1,1).data).join();
r.webgl=!!document.getElementById('g').getContext('webgl');
r.text=c.measureText('hello').width>0;
let left=3;const done=()=>{if(--left==0)window.done=true};
const w=new Worker(URL.createObjectURL(new Blob(["postMessage(6*7)"])));w.onmessage=e=>{r.worker=e.data;done()};
window.onmessage=e=>{r.frame=e.data;done()};
fetch('/data').then(x=>x.text()).then(t=>{r.fetch=t;done()});
</script>"""


class Serve(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = {"/": PAGE % PORT, "/frame": b"<script>parent.postMessage('framed','*')</script>", "/data": b"data"}
        body = body.get(self.path, b"")
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("0.0.0.0", 0), Serve)
PORT = server.server_port
threading.Thread(target=server.serve_forever, daemon=True).start()

user32, advapi32 = ctypes.WinDLL("user32", use_last_error=True), ctypes.WinDLL("advapi32", use_last_error=True)
user32.OpenWindowStationW.restype = user32.GetProcessWindowStation.restype = ctypes.c_void_p


def stations():
    """Each window station here: its rights, and the desktops in it."""
    names, found = [], {}
    kind = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.LPWSTR, wintypes.LPARAM)
    user32.EnumWindowStationsW(kind(lambda n, _: names.append(n) or True), 0)
    for name in names:
        station = user32.OpenWindowStationW(ctypes.c_wchar_p(name), False, 0x20003)
        if not station:
            found[name] = f"error {ctypes.get_last_error()}"
            continue
        desktops, sd, text = [], ctypes.c_void_p(), ctypes.c_void_p()
        user32.EnumDesktopsW(ctypes.c_void_p(station), kind(lambda n, _: desktops.append(n) or True), 0)
        advapi32.GetSecurityInfo(ctypes.c_void_p(station), 7, 5, None, None, None, None, ctypes.byref(sd))
        advapi32.ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, 1, 5, ctypes.byref(text), None)
        found[name] = [ctypes.wstring_at(text) if text else None, desktops]
        user32.CloseWindowStation(ctypes.c_void_p(station))
    return found


def ask(port, method, path, body=None, seconds=60):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data, {"Content-Type": "application/json"},
                                     method=method)
    try:
        return json.load(urllib.request.urlopen(request, timeout=seconds))["value"]
    except urllib.error.HTTPError as error:
        raise RuntimeError(json.loads(error.read())["value"]["message"][:300])


class Browser:
    ports = iter(range(9601, 9999))

    def __init__(self, name):
        self.name, self.port = name, next(self.ports)
        folder, program, options = {
            "chrome": ("CHROMEWEBDRIVER", "chromedriver", {"goog:chromeOptions": {"args": []}}),
            "edge": ("EDGEWEBDRIVER", "msedgedriver", {"ms:edgeOptions": {"args": []}}),
            "firefox": ("GECKOWEBDRIVER", "geckodriver", {"moz:firefoxOptions": {"args": []}}),
        }[name]
        for value in options.values():
            if MODE == "headless":
                value["args"].append("-headless" if name == "firefox" else "--headless=new")
        if name == "firefox":
            options["moz:firefoxOptions"]["binary"] = r"C:\Program Files\Mozilla Firefox\firefox.exe"
        self.driver = subprocess.Popen([os.path.join(os.environ[folder], program + ".exe"), f"--port={self.port}"],
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(60):
            try:
                ask(self.port, "GET", "/status")
                break
            except Exception:
                time.sleep(0.25)
        self.session = "/session/" + ask(self.port, "POST", "/session", {
            "capabilities": {"alwaysMatch": options}})["sessionId"]

    def do(self, method, path, body=None):
        return ask(self.port, method, self.session + path, body)

    def page(self, new):
        """Opens the page, in a new window if asked, and says all that worked there."""
        if new:
            window = self.do("POST", "/window/new", {"type": "window"})
            self.do("POST", "/window", {"handle": window["handle"]})
        self.do("POST", "/url", {"url": f"http://localhost:{PORT}/"})
        for _ in range(80):
            if self.do("POST", "/execute/sync", {"script": "return !!window.done", "args": []}):
                break
            time.sleep(0.1)
        got = self.do("POST", "/execute/sync", {"script": "return window.r", "args": []})
        got["picture"] = len(base64.b64decode(self.do("GET", "/screenshot"))) > 500
        got["print"] = base64.b64decode(self.do("POST", "/print", {}))[:5].decode()
        return got

    def quit(self):
        try:
            self.do("DELETE", "")
        except Exception as error:
            print("quit:", error)
        self.driver.kill()


def attempt(do):
    began = time.time()
    try:
        return do(), round(time.time() - began, 1)
    except Exception as error:
        return f"{type(error).__name__}: {error}", round(time.time() - began, 1)


def popups():
    said = subprocess.run(["wevtutil", "qe", "System", "/q:*[System[(EventID=26)]]", "/f:text", "/c:60", "/rd:true"],
                          capture_output=True, text=True, errors="replace").stdout
    return re.findall(r"Application popup: (.*)", said)


class Run:
    """A run of BetterStudio's that holds Blender until it is killed."""

    def __init__(self):
        self.place = tempfile.mkdtemp()
        says = os.path.join(self.place, "folder")
        self.daemon = subprocess.Popen([EXE, "--exact", "system::a_daemon_runs"], stdout=subprocess.DEVNULL,
                                       stderr=subprocess.DEVNULL, env=os.environ | {"BETTERSTUDIO_TEST_DAEMON": says})
        self.works = False
        for _ in range(100):
            time.sleep(0.1)
            if os.path.exists(says) and os.path.exists(os.path.join(open(says, encoding="utf-8").read(), "pid")):
                self.works = True
                break

    def end(self):
        self.daemon.kill()
        self.daemon.wait()


def show(what, value):
    print("BROWSERS", MODE, what, json.dumps(value), flush=True)


NAMES = ["chrome", "edge", "firefox"]
before = len(popups())


def round_of(label, during):
    global before
    for name in NAMES:
        run = Run() if during else None
        if run:
            show(f"{label} {name}: BetterStudio's run came first", run.works)
        browser, took = attempt(lambda: Browser(name))
        if not isinstance(browser, Browser):
            show(f"{label} {name}: start", [browser, took])
        else:
            show(f"{label} {name}: page", attempt(lambda: browser.page(False)))
            if name != "edge" or during:
                show(f"{label} {name}: stations", stations())
            show(f"{label} {name}: new window", attempt(lambda: browser.page(True)))
            if run:
                run.end()
                time.sleep(1)
                show(f"{label} {name}: after the run", attempt(lambda: browser.page(True)))
            else:
                late = Run()
                show(f"{label} {name}: BetterStudio's run beside a browser that came first", late.works)
                show(f"{label} {name}: page beside it", attempt(lambda: browser.page(True)))
                late.end()
            browser.quit()
        if run:
            run.end()
        now = popups()
        show(f"{label} {name}: error boxes", now[:len(now) - before])
        before = len(now)
        time.sleep(1)


show("stations at first", stations())
if os.path.exists(SWITCH):
    os.remove(SWITCH)
round_of("without BetterStudio", False)
round_of("during a run, as it is", True)
with open(SWITCH, "w") as file:
    file.write("copy")
round_of("during a run, with the person's own rights copied", True)
os.remove(SWITCH)
