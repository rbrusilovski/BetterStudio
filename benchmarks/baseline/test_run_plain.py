"""Tests run_plain.py with a stand-in for Claude Code: python3 -m unittest discover -s benchmarks/baseline"""

import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import run_plain

STUDIO = "mcp__Roblox_Studio__execute_luau"
INIT = {"type": "system", "subtype": "init", "claude_code_version": "9", "tools": ["WebFetch", "WebSearch", STUDIO],
        "mcp_servers": [{"name": "Roblox_Studio", "status": "connected"}]}
RESULT = {"type": "result", "subtype": "success", "is_error": False, "num_turns": 3, "duration_api_ms": 2500,
          "total_cost_usd": 0.5, "result": "Built it.", "permission_denials": [{}],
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

    def test_only_the_plan_and_no_betterstudio_reach_the_run(self):
        with mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": "k", "CLAUDECODE": "1", "BETTERSTUDIO_DAEMON_ADDR": "x"}):
            self.run_it(GOOD)
        argv, env, files = json.loads((self.home / "started.json").read_text())
        self.assertFalse([k for k in env if k.startswith(("ANTHROPIC_", "CLAUDE", "BETTERSTUDIO_"))])
        self.assertEqual(files, [])
        self.assertEqual(argv[argv.index("--max-budget-usd") + 1], "8")
        self.assertEqual(argv[-1], (run_plain.HERE / "request.txt").read_text())

    def test_another_mcp_server_stops_the_run(self):
        other = {**INIT, "mcp_servers": INIT["mcp_servers"] + [{"name": "betterstudio", "status": "connected"}]}
        summary = self.run_it([other], then="time.sleep(60)")
        self.assertFalse(summary["finished"])
        self.assertIn("betterstudio", summary["stopped"])

    def test_another_tool_or_no_studio_stops_the_run(self):
        self.assertIn("Bash", run_plain.not_plain(json.dumps({**INIT, "tools": INIT["tools"] + ["Bash"]})))
        self.assertIn("failed", run_plain.not_plain(json.dumps({**INIT, "mcp_servers": [{"name": "Roblox_Studio", "status": "failed"}]})))
        self.assertIn("missing", run_plain.not_plain(json.dumps({**INIT, "tools": ["WebFetch"]})))

    def test_out_of_time_is_reported_and_use_is_unknown_not_zero(self):
        with mock.patch.object(run_plain, "STOP_MINUTES", 0.03):
            summary = self.run_it(GOOD[:-1], then="time.sleep(60)")
        self.assertFalse(summary["finished"])
        self.assertIn("stopped after", summary["stopped"])
        self.assertIsNone(summary["tokens"])
        self.assertLess(summary["wall_seconds"], 20)

    def test_out_of_money_is_not_finished(self):
        summary = self.run_it([INIT, {**RESULT, "subtype": "error_max_budget_usd", "is_error": True}], then="sys.exit(1)")
        self.assertFalse(summary["finished"])
        self.assertEqual(summary["ended_as"], "error_max_budget_usd")
        self.assertEqual(summary["list_price_usd"], 0.5)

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
