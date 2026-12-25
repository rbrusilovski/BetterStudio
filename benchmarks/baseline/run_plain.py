"""Runs the baseline task once with plain Claude Code and Roblox Studio, and measures it (roadmap 0.7).

    python3 run_plain.py <new folder for the results>      the run. It is paid from the Claude plan
    python3 run_plain.py --summarize <folder of a run>     works out summary.json again. Free

README.md says what "plain" means and how the result is scored. Standard library only.
"""

import argparse
import json
import os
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
    """Without what would change the run or bill something other than the plan."""
    dropped = ("ANTHROPIC_", "CLAUDE", "BETTERSTUDIO_")
    kept = {k: v for k, v in os.environ.items() if not k.startswith(dropped)}
    if "CLAUDE_CONFIG_DIR" in os.environ:  # where the sign-in is
        kept["CLAUDE_CONFIG_DIR"] = os.environ["CLAUDE_CONFIG_DIR"]
    return kept


def check_sign_in(claude, env):
    done = subprocess.run([claude, "auth", "status", "--json"], env=env, capture_output=True, text=True, timeout=60)
    try:
        status = json.loads(done.stdout)
    except ValueError:
        sys.exit("`claude auth status` gave no answer. Nothing was run.")
    if not (status.get("loggedIn") and status.get("authMethod") == "claude.ai" and status.get("apiProvider") == "firstParty"):
        sys.exit("Claude Code isn't signed in to a Claude plan. Nothing was run.")


def stop_group(child, sig):
    try:
        os.killpg(child.pid, sig)
    except ProcessLookupError:
        pass


def run(folder, claude, studio_mcp):
    env = clean_environment()
    check_sign_in(claude, env)
    folder.mkdir(parents=True)  # refuses a folder that exists, so no run is overwritten
    request = (HERE / "request.txt").read_text(encoding="utf-8")
    stopped = None
    with tempfile.TemporaryDirectory() as scratch:
        config = Path(scratch, "mcp.json")
        config.write_text(json.dumps({"mcpServers": {SERVER: {"type": "stdio", "command": studio_mcp, "args": []}}}))
        empty = Path(scratch, "empty")
        empty.mkdir()
        with open(folder / "events.jsonl", "wb") as events, open(folder / "stderr.txt", "wb") as errors:
            began = time.monotonic()
            child = subprocess.Popen(
                command(claude, config, request), cwd=empty, env=env, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=errors, start_new_session=True,
            )
            timed_out = threading.Event()

            def out_of_time():
                timed_out.set()
                stop_group(child, signal.SIGTERM)
                time.sleep(5)
                stop_group(child, signal.SIGKILL)

            timer = threading.Timer(STOP_MINUTES * 60, out_of_time)
            timer.daemon = True
            timer.start()
            try:
                for line in child.stdout:
                    events.write(line)
                    stopped = stopped or not_plain(line)
                    if stopped:
                        break
                    events.flush()
                if stopped:
                    stop_group(child, signal.SIGTERM)
                code = child.wait()
            finally:
                timer.cancel()
                stop_group(child, signal.SIGKILL)
                child.stdout.close()
            seconds = time.monotonic() - began
    if timed_out.is_set():
        stopped = f"stopped after {STOP_MINUTES} minutes"
    measured = {"wall_seconds": round(seconds, 1), "exit_code": code, "stopped": stopped}
    (folder / "measured.json").write_text(json.dumps(measured, indent=2) + "\n")
    return summarize(folder)


def not_plain(line):
    """Why this isn't a plain run, going by Claude Code's first event."""
    event = parse(line)
    if event.get("type") != "system" or event.get("subtype") != "init":
        return None
    servers = {server["name"]: server["status"] for server in event.get("mcp_servers", [])}
    if servers != {SERVER: "connected"}:
        return f"the MCP servers were {servers}, not only Roblox Studio's, connected"
    wanted = set(WEB_TOOLS) | {f"mcp__{SERVER}__{tool}" for tool in STUDIO_TOOLS}
    extra = [t for t in event.get("tools", []) if t in WEB_TOOLS or not t.startswith(f"mcp__{SERVER}__")]
    if not set(extra) <= wanted:
        return f"Claude Code had other tools too: {sorted(set(extra) - wanted)}"
    if f"mcp__{SERVER}__execute_luau" not in event.get("tools", []):
        return "Studio's tools were missing"
    return None


def parse(line):
    try:
        event = json.loads(line)
    except ValueError:
        return {}
    return event if isinstance(event, dict) else {}


def summarize(folder):
    measured = json.loads((folder / "measured.json").read_text())
    calls, failed, names, seen = Counter(), Counter(), {}, set()
    init, result = {}, {}
    for line in (folder / "events.jsonl").read_text(encoding="utf-8", errors="replace").splitlines():
        event = parse(line)
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init":
            init = event
        elif kind == "result":
            result = event
        elif kind in ("assistant", "user"):
            content = event.get("message", {}).get("content")
            for part in content if isinstance(content, list) else []:
                if part.get("type") == "tool_use" and part["id"] not in seen:
                    seen.add(part["id"])
                    names[part["id"]] = part["name"]
                    calls[part["name"]] += 1
                elif part.get("type") == "tool_result" and part.get("is_error"):
                    failed[names.get(part.get("tool_use_id"), "unknown")] += 1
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
        "tool_calls": dict(calls.most_common()),
        "tool_errors": dict(failed.most_common()),
        "refused_calls": len(result.get("permission_denials", [])) if result else None,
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
