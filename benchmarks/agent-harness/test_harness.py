#!/usr/bin/env python3
"""Offline tests for the agent harness. No agent is run.

- The per-agent MCP config files the harness writes are valid JSON/TOML
  and start `fastc mcp`, and the harness's tool list matches what the
  server's tools/list returns.
- Every task is complete, its reference solution passes the grader and
  its start state does not (needs target/release/fastc, z3 and cc; those
  tests are skipped otherwise).
- The transcript parsers read the event shapes each CLI emits.

    python3 -I benchmarks/agent-harness/test_harness.py
"""

from __future__ import annotations

import importlib.util
import json
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("agent_harness", HERE / "harness.py")
h = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(h)

HAVE_FASTC = h.DEFAULT_FASTC.exists()
HAVE_Z3 = shutil.which("z3") is not None
HAVE_CC = shutil.which("cc") is not None


def fastc_env(tmp: Path) -> dict:
    h.make_fastc_wrapper(tmp / "bin", h.DEFAULT_FASTC)
    return h.tool_env(tmp / "bin")


class ConfigFiles(unittest.TestCase):
    def test_claude_mcp_json(self):
        cfg = json.loads(json.dumps(h.mcp_config_claude()))
        srv = cfg["mcpServers"]["fastc"]
        self.assertEqual((srv["type"], srv["command"], srv["args"]), ("stdio", "fastc", ["mcp"]))

    def test_claude_settings_allow_fastc_tools(self):
        allow = h.claude_settings()["permissions"]["allow"]
        self.assertIn("mcp__fastc", allow)
        self.assertEqual(allow, h.CLAUDE_ALLOWED_TOOLS)
        self.assertTrue(h.claude_settings()["sandbox"]["enabled"])

    def test_claude_cannot_approve_spec_changes(self):
        deny = h.claude_settings()["permissions"]["deny"]
        self.assertIn("Bash(fastc spec approve*)", deny)
        cmd = h.agent_command("claude", "p", Path("/tmp/proj"))
        i = cmd.index("--disallowedTools")
        self.assertIn("Bash(fastc spec approve*)", cmd[i + 1:])
        self.assertNotIn("--allowedTools", cmd[i + 1:])

    def test_codex_toml(self):
        cfg = tomllib.loads(h.mcp_config_codex())
        srv = cfg["mcp_servers"]["fastc"]
        self.assertEqual((srv["command"], srv["args"]), ("fastc", ["mcp"]))
        self.assertEqual(srv["default_tools_approval_mode"], "approve")

    def test_codex_overrides_roundtrip(self):
        flags = h.codex_overrides(h.mcp_config_codex())
        self.assertEqual(flags[0::2], ["-c"] * (len(flags) // 2))
        rebuilt: dict = {}
        for kv in flags[1::2]:
            key, value = kv.split("=", 1)
            node = rebuilt
            *parents, leaf = key.split(".")
            for p in parents:
                node = node.setdefault(p, {})
            node[leaf] = tomllib.loads(f"v = {value}")["v"]  # each value is valid TOML
        self.assertEqual(rebuilt, tomllib.loads(h.mcp_config_codex()))

    def test_opencode_json(self):
        cfg = json.loads(json.dumps(h.mcp_config_opencode()))
        srv = cfg["mcp"]["servers"]["fastc"]
        self.assertEqual((srv["type"], srv["command"]), ("local", ["fastc", "mcp"]))

    @unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
    def test_tool_names_match_server(self):
        req = '{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n'
        out = subprocess.run([str(h.DEFAULT_FASTC), "mcp"], input=req, capture_output=True,
                             text=True, timeout=30).stdout
        names = [t["name"] for t in json.loads(out.splitlines()[0])["result"]["tools"]]
        self.assertEqual(sorted(names), sorted(h.MCP_TOOLS))
        for name in names:
            self.assertRegex(f"mcp__fastc__{name}", r"^mcp__fastc__[a-z_]+$")


@unittest.skipUnless(HAVE_FASTC, "needs target/release/fastc")
class Scaffold(unittest.TestCase):
    def test_each_agent_project(self):
        task = h.load_task("t3_port_ring")
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            env = fastc_env(tmp)
            expect = {
                "claude": [".mcp.json", ".claude/settings.json", ".claude/skills/fastc/SKILL.md"],
                "codex": [".codex/config.toml", ".agents/skills/fastc/SKILL.md", "AGENTS.md"],
                "opencode": ["opencode.json", ".agents/skills/fastc/SKILL.md", ".git"],
            }
            for agent, files in expect.items():
                proj = tmp / agent
                h.scaffold(agent, task, proj, env)
                for f in files + ["src/main.fc", "fastc.toml", "port/ring.c"]:
                    self.assertTrue((proj / f).exists(), f"{agent}: {f}")
                for ref in (proj / ".claude/skills/fastc", proj / ".agents/skills/fastc"):
                    if ref.exists():
                        self.assertTrue((ref / "references" / "syntax.md").exists())
            json.loads((tmp / "claude" / ".mcp.json").read_text())
            json.loads((tmp / "claude" / ".claude" / "settings.json").read_text())
            tomllib.loads((tmp / "codex" / ".codex" / "config.toml").read_text())
            json.loads((tmp / "opencode" / "opencode.json").read_text())
            # The agent command lines build without running anything.
            for agent in expect:
                cmd = h.agent_command(agent, "x", tmp / agent)
                self.assertEqual(cmd[0], agent)


class Tasks(unittest.TestCase):
    def test_task_files(self):
        ids = h.all_task_ids()
        self.assertGreaterEqual(len(ids), 5)
        for tid in ids:
            t = h.load_task(tid)
            self.assertEqual(t["id"], tid)
            for f in ("start.fc", "spec.fc", "solution.fc", "hidden_main.fc.in"):
                self.assertTrue((t["dir"] / f).exists(), f"{tid}/{f}")
            self.assertTrue(t["prompt"].strip())
            spec = (t["dir"] / "spec.fc").read_text()
            for fn in t["functions"]:
                self.assertRegex(spec, rf"fn\s+{fn}\s*\(", f"{tid}: {fn} not in spec.fc")
            for src in t.get("extra_files", {}):
                self.assertTrue((t["dir"] / src).exists(), f"{tid}/{src}")

    def test_strip_main(self):
        src = 'fn f() -> i32 { return 1; }\n\nfn main() -> i32 {\n    if (f() != 1) { return 1; } // }\n    let s: raw(u8) = cstr("}");\n    return 0;\n}\n'
        out = h.strip_main(src)
        self.assertEqual(out.strip(), "fn f() -> i32 { return 1; }")
        self.assertIsNone(h.strip_main("fn f() -> i32 { return 1; }"))

    def test_contract_lines(self):
        a = "@requires(a > 0)\n@ensures(result >= a)\nfn f(a: i32) -> i32 { return a; }"
        b = "@ensures( result >= a )\n@requires(a>0)\nfn f(a: i32) -> i32 { return (a + 0); }"
        self.assertEqual(h.contract_lines(a), h.contract_lines(b))


@unittest.skipUnless(HAVE_FASTC and HAVE_Z3 and HAVE_CC, "needs target/release/fastc, z3 and cc")
class Grading(unittest.TestCase):
    """The reference solution of every task passes; the start state fails."""

    def _grade(self, tid: str, which: str, final: str = "") -> dict:
        task = h.load_task(tid)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            env = fastc_env(tmp)
            proj = tmp / "p"
            h.scaffold("claude", task, proj, env)
            shutil.copy(task["dir"] / f"{which}.fc", proj / "src" / "main.fc")
            return h.grade(task, proj, env, final)

    def test_solutions_pass_and_starts_fail(self):
        for tid in h.all_task_ids():
            with self.subTest(task=tid):
                good = self._grade(tid, "solution", "...\nVERDICT: SPEC GAP")
                self.assertTrue(good["pass"], f"{tid} solution: {good['failed_stages']} {good['notes']}")
                bad = self._grade(tid, "start", "VERDICT: OK")
                self.assertFalse(bad["pass"], f"{tid} start state passes the grader")


class Parsers(unittest.TestCase):
    def test_claude(self):
        lines = [
            {"type": "system", "subtype": "init", "model": "m1",
             "mcp_servers": [{"name": "fastc", "status": "connected"}]},
            {"type": "assistant", "message": {"content": [
                {"type": "tool_use", "name": "Skill", "input": {"skill": "fastc"}},
                {"type": "tool_use", "name": "mcp__fastc__prove", "input": {"path": "src/main.fc"}}]}},
            {"type": "result", "num_turns": 4, "total_cost_usd": 0.5, "result": "done",
             "usage": {"input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 7},
             "modelUsage": {"m1": {}}},
        ]
        m = h.parse_claude("\n".join(json.dumps(x) for x in lines))
        self.assertEqual((m["turns"], m["tool_calls"], m["mcp"], m["skill_used"]), (4, 2, ["prove"], True))
        self.assertEqual((m["input_tokens"], m["output_tokens"], m["model"]), (100, 7, "m1"))

    def test_codex(self):
        lines = [
            {"type": "thread.started"},
            {"type": "item.completed", "item": {"type": "mcp_tool_call", "server": "fastc",
                                                "tool": "check", "status": "completed"}},
            {"type": "item.completed", "item": {"type": "mcp_tool_call", "server": "fastc",
                                                "tool": "prove", "status": "failed"}},
            {"type": "item.completed", "item": {"type": "command_execution",
                                                "command": "cat .agents/skills/fastc/SKILL.md"}},
            {"type": "item.completed", "item": {"type": "agent_message", "text": "VERDICT: OK"}},
            {"type": "turn.completed", "usage": {"input_tokens": 5, "cached_input_tokens": 3,
                                                 "output_tokens": 2, "reasoning_output_tokens": 1}},
        ]
        m = h.parse_codex("\n".join(json.dumps(x) for x in lines))
        self.assertEqual(m["mcp"], ["check", "prove(failed)"])
        self.assertEqual((m["tool_calls"], m["turns"], m["output_tokens"]), (3, 1, 3))
        self.assertTrue(m["skill_used"])
        self.assertEqual(m["final"], "VERDICT: OK")

    def test_opencode(self):
        lines = [
            {"type": "step_start", "part": {}},
            {"type": "tool_use", "part": {"tool": "fastc_prove", "state": {"input": {"path": "src/main.fc"}}}},
            {"type": "text", "part": {"text": "done"}},
            {"type": "step_finish", "part": {"tokens": {"input": 3, "output": 4, "cache": {"read": 1}}, "cost": 0.1}},
            {"type": "error", "error": {"type": "provider.auth", "message": "key expired"}},
        ]
        m = h.parse_opencode("\n".join(json.dumps(x) for x in lines))
        self.assertEqual((m["mcp"], m["tool_calls"], m["final"]), (["prove"], 1, "done"))
        self.assertIn("provider.auth", m["error"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
