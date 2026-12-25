"""Runs the baseline task once with plain Claude Code and Roblox Studio, and measures it (roadmap 0.7).

    python3 run_plain.py <new folder for the results>      the run. It is paid from the Claude plan
    python3 run_plain.py --summarize <folder of a run>     works out summary.json again. Free

README.md says what "plain" means and how the result is scored. Standard library only.
"""

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL = "claude-opus-5-6"
EFFORT = "high"
# Claude Code looks at the money after each reply, so the last reply can go over it.
STOP_USD = 8
STOP_MINUTES = 45
# How long a stopped run gets to write down what it used.
GRACE_SECONDS = 30

SERVER = "Roblox_Studio"
STUDIO_MCP = "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP"
STUDIO_TOOLS = [
    "character_navigation",
    "execute_luau",
    "get_best_practices",
    "get_console_output",
    "get_roblox_skill",
    "get_studio_state",
    "http_get",
    "inspect_instance",
    "list_roblox_skills",
    "list_roblox_studios",
    "multi_edit",
    "screen_capture",
    "script_grep",
    "script_read",
    "script_search",
    "search_game_tree",
    "start_stop_play",
    "user_keyboard_input",
    "user_mouse_input",
]
# They upload, make assets, reach other places, save, or start agents whose cost isn't counted. Named here
# so that the agent isn't offered them. A tool that is in neither list is refused when it is called.
WITHHELD_TOOLS = [
    "auto_setup_avatar",
    "capture_plugin_gui",
    "close_place",
    "create_skill",
    "edit_skill",
    "generate_animation",
    "generate_animation_from_video",
    "generate_avatar",
    "generate_material",
    "generate_mesh",
    "generate_procedural_model",
    "generate_scene",
    "generate_texture",
    "get_permissions",
    "insert_asset",
    "list_place",
    "list_plugin_actions",
    "list_plugin_guis",
    "open_cloud_invoke",
    "open_place",
    "open_plugin",
    "request_permission_change",
    "save_place",
    "search_asset",
    "segment_mesh",
    "store_image",
    "subagent",
    "submit_feedback",
    "upload_image",
    "video_capture",
    "wait_job_finished",
]
WEB_TOOLS = ["WebFetch", "WebSearch"]


def command(claude, mcp_config, request):
    """Claude Code without the user's settings, plugins, skills, CLAUDE.md or other MCP servers."""
    allowed = WEB_TOOLS + [f"mcp__{SERVER}__{tool}" for tool in STUDIO_TOOLS]
    return [
        claude, "-p", "--output-format", "stream-json", "--verbose",
        "--model", MODEL, "--effort", EFFORT, "--max-budget-usd", str(STOP_USD),
        "--tools", ",".join(WEB_TOOLS), "--allowedTools", ",".join(allowed),
        "--disallowedTools", ",".join(f"mcp__{SERVER}__{tool}" for tool in WITHHELD_TOOLS),
        "--permission-mode", "dontAsk", "--setting-sources", "", "--disable-slash-commands",
        "--strict-mcp-config", "--mcp-config", str(mcp_config), "--no-session-persistence",
        "--", request,
    ]


def clean_environment():
    """Only what a program needs to start and find its sign-in, so that nothing else changes the run or pays for it."""
    keep = {
        "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "TERM", "CLAUDE_CONFIG_DIR",
        "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS",
    }
    return {k: v for k, v in os.environ.items() if k in keep}


def check_sign_in(claude, env):
    done = subprocess.run([claude, "auth", "status", "--json"], env=env, capture_output=True, text=True, timeout=60)
    try:
        status = json.loads(done.stdout)
    except ValueError:
        sys.exit("`claude auth status` gave no answer. Nothing was run.")
    if not (status.get("loggedIn") and status.get("authMethod") == "claude.ai" and status.get("apiProvider") == "firstParty"):
        sys.exit("Claude Code isn't signed in to a Claude plan. Nothing was run.")


class Run:
    """The one run. Whoever stops it first says why. It gets time to write down what it used."""

    def __init__(self, child, folder):
        self.child, self.folder = child, folder
        self.wall, self.awake = time.time(), time.monotonic()
        self.lines, self.stopped, self.lines_at_stop = 0, None, None
        self.lock = threading.RLock()  # a signal can arrive while this thread holds it
        # Kept from the start, so that a run whose script is killed can still be summarized.
        self.save(None, "this script ended before the run did")

    def seconds(self):
        return time.time() - self.wall

    def save(self, code, stopped):
        # The monotonic clock stands still while a Mac sleeps, and the wall clock doesn't.
        asleep = max(0.0, self.seconds() - (time.monotonic() - self.awake))
        measured = {
            "wall_seconds": round(self.seconds(), 1), "asleep_seconds": round(asleep, 1), "exit_code": code,
            "stopped": stopped, "lines_at_stop": self.lines_at_stop,
        }
        (self.folder / "measured.json").write_text(json.dumps(measured, indent=2) + "\n")

    def stop(self, why):
        with self.lock:
            if self.stopped:
                return
            self.stopped, self.lines_at_stop = why, self.lines
        threading.Thread(target=self.end, daemon=True).start()

    def end(self):
        # On SIGINT Claude Code still writes its last event, with the tokens and the price. On SIGTERM it doesn't.
        self.child.send_signal(signal.SIGINT)
        try:
            self.child.wait(GRACE_SECONDS)
        except subprocess.TimeoutExpired:
            stop_group(self.child, signal.SIGKILL)

    def watch_the_time(self):
        while self.child.poll() is None and not self.stopped:
            if self.seconds() > STOP_MINUTES * 60:
                self.stop(f"stopped after {STOP_MINUTES} minutes")
            time.sleep(0.5)


def stop_group(child, sig):
    try:
        os.killpg(child.pid, sig)
    except ProcessLookupError:
        pass


def keep_awake():
    """Keeps a Mac and its screen awake while this script runs. It changes no setting."""
    if sys.platform == "darwin":
        subprocess.Popen(["/usr/bin/caffeinate", "-di", "-w", str(os.getpid())])


def run(folder, claude, studio_mcp):
    env = clean_environment()
    check_sign_in(claude, env)
    folder.mkdir(parents=True)  # refuses a folder that exists, so no run is overwritten
    request = (HERE / "request.txt").read_text(encoding="utf-8")
    keep_awake()
    with tempfile.TemporaryDirectory() as scratch:
        config = Path(scratch, "mcp.json")
        config.write_text(json.dumps({"mcpServers": {SERVER: {"type": "stdio", "command": studio_mcp, "args": []}}}))
        empty = Path(scratch, "empty")
        empty.mkdir()
        with open(folder / "events.jsonl", "wb") as events, open(folder / "stderr.txt", "wb") as errors:
            child = subprocess.Popen(
                command(claude, config, request), cwd=empty, env=env, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=errors, start_new_session=True,
            )
            this = Run(child, folder)
            # Asked to end, this script first ends the run it pays for.
            before = {s: signal.signal(s, lambda *_: this.stop("somebody stopped the script"))
                      for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)}
            threading.Thread(target=this.watch_the_time, daemon=True).start()
            try:
                for line in child.stdout:
                    events.write(line)
                    events.flush()
                    this.lines += 1
                    why = not_plain(line) or real_money(line)
                    if why:
                        this.stop(why)
                code = child.wait()
            finally:
                stop_group(child, signal.SIGKILL)
                child.stdout.close()
                for sig, handler in before.items():
                    signal.signal(sig, handler)
    this.save(code, this.stopped)
    return summarize(folder)


def not_plain(line):
    """Why this isn't a plain run, going by Claude Code's first event."""
    event = parse(line)
    if event.get("type") != "system" or event.get("subtype") != "init":
        return None
    servers = {server["name"]: server["status"] for server in event.get("mcp_servers", [])}
    if servers != {SERVER: "connected"}:
        return f"the MCP servers were {servers}, not only Roblox Studio's, connected"
    others = {tool for tool in event.get("tools", []) if not tool.startswith(f"mcp__{SERVER}__")} - set(WEB_TOOLS)
    if others:
        return f"Claude Code had other tools too: {sorted(others)}"
    if f"mcp__{SERVER}__execute_luau" not in event.get("tools", []):
        return "Studio's tools were missing"
    return None


def real_money(line):
    event = parse(line)
    # Claude Code has two names for it, and which one an account gets isn't known.
    if event.get("type") == "rate_limit_event" and re.search(r'"(isUsingOverage|overageInUse)": true', json.dumps(event)):
        return "the plan's limit was used up, and extra usage is billed as real money"
    return None


def parse(line):
    try:
        event = json.loads(line)
    except ValueError:
        return {}
    return event if isinstance(event, dict) else {}


def text_of(content):
    if isinstance(content, str):
        return content
    return "\n".join(part.get("text", "") for part in content or [] if isinstance(part, dict))


# What a person has to look at after the run. A hit isn't proof, and no hit isn't proof either.
LOOK_AT = {
    "upload, publish, save or store": re.compile(
        r"Create\w*Async|Publish|SavePlace|InsertService|LoadAsset|GetObjects|DataStore|RequestAsync|PostAsync"
        r"|GetAsync|MarketplaceService|open_cloud|upload|ToRoblox|Generate\w*Async|require\(\s*\d|rbxassetid", re.I),
    "BetterStudio's own pages": re.compile(r"betterstudio|rbrusilovski", re.I),
}


def look_at(name, given, answered):
    """Which of LOOK_AT a tool call touches. The place itself names BetterStudio, so that counts on the web only."""
    found = []
    web = WEB_TOOLS + [f"mcp__{SERVER}__http_get"]
    if LOOK_AT["upload, publish, save or store"].search(given) and name not in web:
        found.append("upload, publish, save or store")
    if name in web and LOOK_AT["BetterStudio's own pages"].search(given + answered):
        found.append("BetterStudio's own pages")
    return found


def summarize(folder):
    measured = json.loads((folder / "measured.json").read_text())
    calls, failed, asked, look = Counter(), Counter(), {}, []
    init, result, refused, extra_usage = {}, {}, set(), False
    lines = (folder / "events.jsonl").read_text(encoding="utf-8", errors="replace").splitlines()
    for number, line in enumerate(lines, 1):
        event = parse(line)
        kind = event.get("type")
        extra_usage = extra_usage or bool(real_money(line))
        if kind == "system" and event.get("subtype") == "init":
            init = event
        elif kind == "result":
            result = event
        elif kind in ("assistant", "user"):
            content = event.get("message", {}).get("content")
            for part in content if isinstance(content, list) else []:
                if part.get("type") == "tool_use" and part["id"] not in asked:
                    asked[part["id"]] = part
                    calls[part["name"]] += 1
                elif part.get("type") == "tool_result":
                    key, text = part.get("tool_use_id"), text_of(part.get("content"))
                    call = asked.get(key, {"name": "unknown"})
                    given = json.dumps(call.get("input", {}))
                    look += [{"line": number, "tool": call["name"], "what": what} for what in look_at(call["name"], given, text)]
                    if "No such tool available" in text:
                        refused.add(key)
                    # Studio gives some failures as an ordinary answer (decision 0007).
                    elif part.get("is_error") or text.startswith("Error:"):
                        # Our own stop cuts a call off. That isn't the agent's error.
                        if measured["lines_at_stop"] is None or number <= measured["lines_at_stop"]:
                            failed[key] = 1
    refused |= {denial.get("tool_use_id") for denial in result.get("permission_denials", [])}
    errors = Counter(asked.get(key, {"name": "unknown"})["name"] for key in failed if key not in refused)
    tokens = Counter()
    for used in result.get("modelUsage", {}).values():
        for ours, theirs in (("input", "inputTokens"), ("output", "outputTokens"),
                             ("cache_read", "cacheReadInputTokens"), ("cache_write", "cacheCreationInputTokens")):
            tokens[ours] += used.get(theirs, 0)
    summary = {
        "finished": bool(result) and not result.get("is_error") and measured["stopped"] is None,
        "ended_as": result.get("subtype"),
        **measured,
        "model_seconds": round(result["duration_api_ms"] / 1000, 1) if "duration_api_ms" in result else None,
        "turns": result.get("num_turns"),
        # Without a last event, what was used isn't known. That isn't zero.
        "tokens": dict(tokens) if result else None,
        "models": sorted(result.get("modelUsage", {})) if result else None,
        "list_price_usd": result.get("total_cost_usd"),
        "extra_usage_billed": extra_usage,
        "tool_calls": dict(calls.most_common()),
        "tool_errors": dict(errors.most_common()),
        "refused_calls": len(refused),
        "look_at": look,
        "asked_for": {"model": MODEL, "effort": EFFORT, "stop_usd": STOP_USD, "stop_minutes": STOP_MINUTES},
        "claude_code": init.get("claude_code_version"),
        "tools_offered": sorted(init.get("tools", [])),
    }
    (folder / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    (folder / "final-message.md").write_text((result.get("result") or "(none)") + "\n", encoding="utf-8")
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--summarize", action="store_true")
    parser.add_argument("--claude", default="claude")
    parser.add_argument("--studio-mcp", default=STUDIO_MCP)
    args = parser.parse_args()
    if args.summarize:
        summary = summarize(args.folder)
    else:
        summary = run(args.folder, args.claude, args.studio_mcp)
    print(json.dumps(summary, indent=2))
    sys.exit(0 if summary["finished"] else 1)


if __name__ == "__main__":
    main()
