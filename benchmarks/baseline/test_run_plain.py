"""Tests run_plain.py with a stand-in for Claude Code: python3 -m unittest discover -s benchmarks/baseline"""

import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

import run_plain

STUDIO = "mcp__Roblox_Studio__execute_luau"
INIT = {"type": "system", "subtype": "init", "claude_code_version": "9", "tools": ["WebFetch", "WebSearch", STUDIO],
        "mcp_servers": [{"name": "Roblox_Studio", "status": "connected"}]}
RESULT = {"type": "result", "subtype": "success", "is_error": False, "num_turns": 3, "duration_api_ms": 2500,
          "total_cost_usd": 0.5, "result": "Built it.", "permission_denials": [{"tool_use_id": "z"}],
          "modelUsage": {"claude-opus-5-6": {"inputTokens": 1, "outputTokens": 2, "cacheReadInputTokens": 3, "cacheCreationInputTokens": 4},
                         "claude-haiku-5-5": {"inputTokens": 10, "outputTokens": 20}}}


def call(name, key):
    return {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": key, "name": name}]}}


def answer(key, bad):
    return {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": key, "is_error": bad}]}}


GOOD = [INIT, call(STUDIO, "a"), answer("a", True), call(STUDIO, "b"), answer("b", False), RESULT]
SIGNED_IN = {"loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty"}


class RunPlain(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.home = Path(scratch.name)
        self.results = self.home / "results"

    def stand_in(self, events, then="", sign_in=SIGNED_IN):
        """A program that answers `auth status`, and otherwise notes how it was started and writes the events."""
        program = self.home / "claude"
        program.write_text(f"""#!{sys.executable}
import json, os, sys, time
if sys.argv[1] == "auth":
    print({json.dumps(json.dumps(sign_in))}); sys.exit()
open({str(self.home / 'started.json')!r}, "w").write(json.dumps([sys.argv, dict(os.environ), os.listdir(".")]))
for event in json.loads({json.dumps(json.dumps(events))}): print(json.dumps(event), flush=True)
{then}
""")
        program.chmod(0o755)
        return str(program)

    def run_it(self, *args, **kwargs):
        return run_plain.run(self.results, self.stand_in(*args, **kwargs), "/no/StudioMCP")

    def test_a_whole_run_is_counted(self):
        summary = self.run_it(GOOD)
        self.assertTrue(summary["finished"])
        self.assertEqual(summary["tokens"], {"input": 11, "output": 22, "cache_read": 3, "cache_write": 4})
        self.assertEqual(summary["tool_calls"], {STUDIO: 2})
        self.assertEqual(summary["tool_errors"], {STUDIO: 1})
        self.assertEqual((summary["model_seconds"], summary["refused_calls"]), (2.5, 1))
        self.assertEqual((self.results / "final-message.md").read_text(), "Built it.\n")
        self.assertEqual(run_plain.summarize(self.results), summary)

    def test_the_run_is_started_exactly_so(self):
        """Every word here keeps the run plain, limited or harmless. Change one only on purpose."""
        with mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": "k", "CLAUDECODE": "1", "BETTERSTUDIO_DAEMON_ADDR": "x",
                                          "DISABLE_PROMPT_CACHING": "1", "CLAUDE_CONFIG_DIR": "/c"}):
            self.run_it(GOOD)
        argv, env, files = json.loads((self.home / "started.json").read_text())
        self.assertLessEqual(set(env) - {"LC_CTYPE", "__CF_USER_TEXT_ENCODING"}, {
            "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "TERM", "CLAUDE_CONFIG_DIR",
            "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS"})
        self.assertEqual(files, [])
        config = argv[argv.index("--mcp-config") + 1]
        studio = ("character_navigation execute_luau get_best_practices get_console_output get_roblox_skill get_studio_state "
                  "http_get inspect_instance list_roblox_skills list_roblox_studios multi_edit screen_capture script_grep "
                  "script_read script_search search_game_tree start_stop_play user_keyboard_input user_mouse_input").split()
        withheld = argv[argv.index("--disallowedTools") + 1]
        self.assertEqual(argv[1:], [
            "-p", "--output-format", "stream-json", "--verbose", "--model", "claude-opus-5-6", "--effort", "high",
            "--max-budget-usd", "8", "--tools", "WebFetch,WebSearch",
            "--allowedTools", ",".join(["WebFetch", "WebSearch"] + [f"mcp__Roblox_Studio__{tool}" for tool in studio]),
            "--disallowedTools", withheld, "--permission-mode", "dontAsk", "--setting-sources", "",
            "--disable-slash-commands", "--strict-mcp-config", "--mcp-config", config, "--no-session-persistence",
            "--", (run_plain.HERE / "request.txt").read_text()])
        self.assertEqual((run_plain.STOP_MINUTES, run_plain.GRACE_SECONDS), (45, 30))
        for tool in ("upload_image", "store_image", "save_place", "insert_asset", "open_cloud_invoke", "generate_mesh", "subagent"):
            self.assertIn(f"mcp__Roblox_Studio__{tool}", withheld.split(","))

    def test_no_studio_tool_is_forgotten(self):
        recorded = run_plain.HERE.parents[1] / "adapters/studio/tests/fixtures/tools/0.751.0.7511598-macos.json"
        names = set(re.findall(r'"name": ?"([a-z_]+)"', recorded.read_text()))
        self.assertEqual(names, set(run_plain.STUDIO_TOOLS) | set(run_plain.WITHHELD_TOOLS))

    def test_another_mcp_server_stops_the_run(self):
        other = {**INIT, "mcp_servers": INIT["mcp_servers"] + [{"name": "betterstudio", "status": "connected"}]}
        summary = self.run_it([other], then="time.sleep(60)")
        self.assertFalse(summary["finished"])
        self.assertIn("betterstudio", summary["stopped"])

    def test_another_tool_or_no_studio_stops_the_run(self):
        self.assertIn("Bash", run_plain.not_plain(json.dumps({**INIT, "tools": INIT["tools"] + ["Bash"]})))
        self.assertIn("failed", run_plain.not_plain(json.dumps({**INIT, "mcp_servers": [{"name": "Roblox_Studio", "status": "failed"}]})))
        self.assertIn("missing", run_plain.not_plain(json.dumps({**INIT, "tools": ["WebFetch"]})))

    # A stand-in that, like Claude Code, writes its last event on SIGINT, after the call that was cut off.
    ENDS_WELL = f"""
import signal
def last(*_):
    for event in json.loads({json.dumps(json.dumps([answer("b", True), RESULT]))}): print(json.dumps(event), flush=True)
    os._exit(0)
signal.signal(signal.SIGINT, last)
print("{{}}", flush=True)
time.sleep(60)"""

    def test_out_of_time_keeps_what_was_used(self):
        with mock.patch.object(run_plain, "STOP_MINUTES", 0.03):
            summary = self.run_it(GOOD[:4], then=self.ENDS_WELL)
        self.assertFalse(summary["finished"])
        self.assertIn("stopped after", summary["stopped"])
        self.assertEqual((summary["tokens"]["input"], summary["list_price_usd"]), (11, 0.5))
        self.assertEqual(summary["tool_errors"], {STUDIO: 1})  # "a", and not "b", which our stop cut off

    def test_a_run_that_does_not_end_is_killed_and_its_use_is_unknown_not_zero(self):
        with mock.patch.object(run_plain, "STOP_MINUTES", 0.02), mock.patch.object(run_plain, "GRACE_SECONDS", 1):
            summary = self.run_it(GOOD[:-1], then="import signal; signal.signal(signal.SIGINT, signal.SIG_IGN); time.sleep(60)")
        self.assertLess(summary["wall_seconds"], 20)
        self.assertIsNone(summary["tokens"])
        self.assertIsNone(summary["list_price_usd"])

    def test_extra_usage_stops_the_run(self):
        for number, name in enumerate(("isUsingOverage", "overageInUse")):
            with self.subTest(name):
                self.results = self.home / f"results-{number}"
                within = {"type": "rate_limit_event", "rate_limit_info": {name: False}}
                over = {"type": "rate_limit_event", "rate_limit_info": {name: True}}
                self.assertIsNone(run_plain.real_money(json.dumps(within)))
                summary = self.run_it([INIT, within, over], then=self.ENDS_WELL)
                self.assertIn("real money", summary["stopped"])
                self.assertTrue(summary["extra_usage_billed"])

    def test_stopping_the_script_ends_the_paid_run(self):
        claude = self.stand_in(GOOD[:4], then=self.ENDS_WELL)
        for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            with self.subTest(sig.name):
                results = self.home / sig.name
                script = subprocess.Popen([sys.executable, run_plain.__file__, str(results), "--claude", claude], stdout=subprocess.PIPE)
                events = results / "events.jsonl"
                for _ in range(200):
                    if events.exists() and events.read_bytes().endswith(b"{}\n"):
                        break
                    time.sleep(0.05)
                self.assertEqual(json.loads((results / "measured.json").read_text())["stopped"], "this script ended before the run did")
                script.send_signal(sig)
                summary = json.loads(script.communicate(timeout=20)[0])
                self.assertEqual(summary["stopped"], "somebody stopped the script")
                self.assertEqual(summary["list_price_usd"], 0.5)

    def test_sleep_shows_and_counts_towards_the_limit(self):
        real, began = time.time, time.time()
        # As if the Mac slept for an hour, half a second into the run: only the wall clock goes on.
        with mock.patch.object(run_plain.time, "time", lambda: real() + (3600 if real() - began > 0.5 else 0)):
            summary = self.run_it(GOOD[:4], then=self.ENDS_WELL)
        self.assertIn("stopped after 45 minutes", summary["stopped"])
        self.assertAlmostEqual(summary["asleep_seconds"], 3600, delta=1)

    def test_a_mac_is_kept_awake_while_the_script_lives(self):
        with mock.patch.object(run_plain.sys, "platform", "darwin"), mock.patch.object(run_plain.subprocess, "Popen") as start:
            run_plain.keep_awake()
        start.assert_called_once_with(["/usr/bin/caffeinate", "-di", "-w", str(os.getpid())])
        with mock.patch.object(run_plain, "keep_awake") as awake:
            self.run_it(GOOD)
        awake.assert_called_once()

    def test_what_a_person_must_look_at_is_named(self):
        def luau(key, code):
            return {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": key, "name": STUDIO, "input": {"code": code}}]}}
        search = {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "w", "name": "WebSearch", "input": {"query": "chest"}}]}}
        page = answer("w", False)
        page["message"]["content"][0]["content"] = [{"type": "text", "text": "github.com/rbrusilovski/BetterStudio"}]
        quiet = answer("q", False)
        quiet["message"]["content"][0]["content"] = "Error: Could not find BetterStudioFixture"
        gone = answer("g", True)
        gone["message"]["content"][0]["content"] = "<tool_use_error>Error: No such tool available: x</tool_use_error>"
        summary = self.run_it([INIT, luau("u", "AssetService:CreateAssetAsync(x)"), answer("u", False), search, page,
                               luau("q", "print(1)"), quiet, luau("g", ""), gone, RESULT])
        self.assertEqual([(hit["tool"], hit["what"]) for hit in summary["look_at"]],
                         [(STUDIO, "upload, publish, save or store"), ("WebSearch", "BetterStudio's own pages")])
        self.assertEqual(summary["tool_errors"], {STUDIO: 1})
        self.assertEqual(summary["refused_calls"], 2)  # "g", and the one the last event names

    def test_out_of_money_is_not_finished(self):
        summary = self.run_it([INIT, {**RESULT, "subtype": "error_max_budget_usd", "is_error": True}], then="sys.exit(1)")
        self.assertFalse(summary["finished"])
        self.assertEqual(summary["ended_as"], "error_max_budget_usd")
        self.assertEqual(summary["list_price_usd"], 0.5)

    def test_calls_that_can_reach_out_are_named(self):
        studio, upload, ours = "mcp__Roblox_Studio__", ["upload, publish, save or store"], ["BetterStudio's own pages"]
        for code in ("plugin:SaveSelectedToRoblox()", "a:GenerateMeshAsync()", "require( 123)", 'x = "rbxassetid://1"', "s:SavePlaceAsync()"):
            self.assertEqual(run_plain.look_at(studio + "execute_luau", code, ""), upload, code)
        self.assertEqual(run_plain.look_at(studio + "execute_luau", "require(script.Config)", ""), [])
        self.assertEqual(run_plain.look_at(studio + "http_get", "https://github.com/rbrusilovski/BetterStudio", ""), ours)

    def test_no_plan_means_no_run(self):
        with self.assertRaises(SystemExit):
            self.run_it(GOOD, sign_in={**SIGNED_IN, "authMethod": "api_key"})
        self.assertFalse(self.results.exists())

    def test_an_earlier_run_is_never_overwritten(self):
        self.results.mkdir()
        with self.assertRaises(FileExistsError):
            self.run_it(GOOD)


if __name__ == "__main__":
    unittest.main()
