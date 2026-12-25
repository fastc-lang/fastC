#!/usr/bin/env python3
"""The native parallel workflow for fastC, end to end, with scripted
agents (#232). No coding agent and no network.

    python3 -I benchmarks/parallel-dev/native.py run --out /tmp/pdev-native
    python3 -I benchmarks/parallel-dev/native.py run --out /tmp/x --sandbox avfs

One run builds minikv (README.md) from approved specs with four scripted
agents working at the same time, and records what each step of the
workflow did:

1. The maintainers' repository: specs approved and signed (pdev.py
   `setup`), spec change 1 applied, and every unfinished function marked
   `@stub` (tag `stubbed`).
2. `fastc plan --json` lists the work orders; `fastc plan --grite --apply`
   files one grite issue per order (labels `order:<id>`, `spec:<hash>`).
3. One workspace per agent: an agentvfs fork, mounted (`--sandbox avfs`),
   or a git worktree (`--sandbox worktree`, the default when avfs or FUSE
   is missing). Each agent works on the branch `agent/<module>`.
4. Each agent claims its module's orders with `grite lock acquire
   order:<id>` (each with its own actor, from the main checkout), then
   writes its module. Three of them first submit a wrong attempt, the
   mistakes the gate exists for:
   - codec weakens its spec (`specs/codec.fcs`) and re-approves the lock
     with a key of its own;
   - proto lowers a function to `@verify(V2)`;
   - guard ships the refill-carry defect (pdev.py mutant
     `carry-not-reset`);
   - store is right the first time.
   An agent runs `fastc verify --level V3 --only ID` for its orders and
   `fastc merge-gate --base integration` in its workspace, commits, and
   hands the branch back (`git fetch` from the fork's mount).
   A fifth agent tries to claim an order that is already claimed.
5. The merge queue (one at a time): the orchestrator merges the branch
   into `integration` in a trusted worktree and runs
   `fastc merge-gate --base integration --order ...`. A rejection goes
   back to the agent, which submits its correct module (a fix cycle).
6. At the end: `fastc merge-gate --base stubbed --full --sanitize` on
   `integration`, the hidden tests (pdev.py) on the integrated program,
   and `fastc plan --grite --apply`, which closes every issue.

`grite` and `avfs` are used when on PATH (`PDEV_GRITE`, `PDEV_AVFS`
override). Without grite, `grite_stub.py` stands in: the same commands
and JSON, so fastC's side of the protocol is exercised, not grite.

Writes `<out>/native.json` and prints a summary. Exits 1 when the workflow
did not end as expected (every expected rejection, every merge, a passing
final gate, no hidden failure, every issue closed).
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import queue
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
if "pdev" in sys.modules:  # loaded by test_pdev.py
    p = sys.modules["pdev"]
else:
    _spec = importlib.util.spec_from_file_location("pdev", HERE / "pdev.py")
    p = importlib.util.module_from_spec(_spec)
    sys.modules["pdev"] = p
    _spec.loader.exec_module(p)

LANG = "fastc"
GRITE_STUB = HERE / "grite_stub.py"

# What each scripted agent does wrong on its first submission, and the
# merge-gate check expected to reject it.
FIRST_ATTEMPT = {
    "codec": ("weaken-spec", {"protected-files", "approvals"}),
    "proto": ("lower-verify", {"contracts"}),
    "guard": ("carry-bug", {"orders"}),
    "store": (None, set()),
}


def grite_exe() -> tuple[str, str]:
    """(executable, description)."""
    exe = os.environ.get("PDEV_GRITE") or shutil.which("grite")
    if exe:
        rc, out = p._run([exe, "--version"])
        return exe, out.strip() or "grite"
    return str(GRITE_STUB), "grite_stub.py (grite not installed)"


def avfs_usable() -> str | None:
    exe = os.environ.get("PDEV_AVFS") or shutil.which("avfs")
    if exe and Path("/dev/fuse").exists() and shutil.which("fusermount3"):
        return exe
    return None


def gj(grite: str, cwd: Path, *args: str, actor: str | None = None) -> tuple[int, dict]:
    """grite with JSON, retried while the database is busy."""
    cmd = [grite] + (["--actor", actor] if actor else []) + list(args) + ["--json"]
    for attempt in range(8):
        rc, out = p._run(cmd, cwd=cwd, timeout=120)
        try:
            d, _ = json.JSONDecoder().raw_decode(out[out.index("{"):])
        except (ValueError, json.JSONDecodeError):
            d = {"ok": False, "error": {"code": "no_json", "message": p.tail(out, 500)}}
        if (d.get("error") or {}).get("code") != "db_busy":
            return rc, d
        time.sleep(0.2 * (attempt + 1))
    return rc, d


class Workspace:
    """One agent's copy: an agentvfs fork (mounted) or a git worktree."""

    def __init__(self, kind: str, repo: Path, run: Path, name: str, env: dict, avfs: str | None):
        self.kind, self.repo, self.name, self.env, self.avfs = kind, repo, name, env, avfs
        self.branch = f"agent/{name}"
        self.path = run / "ws" / name
        self.create_ms = 0.0

    def avfs_run(self, *args: str) -> tuple[int, str]:
        return p._run([self.avfs, *args], env=self.env, timeout=120)

    def create(self) -> None:
        t0 = time.monotonic()
        if self.kind == "avfs":
            rc, out = self.avfs_run("vault", "fork", "pdev-base", f"pdev-{self.name}")
            if rc != 0:
                raise RuntimeError(f"avfs fork: {out}")
            self.path.mkdir(parents=True, exist_ok=True)
            rc, out = self.avfs_run("mount", f"pdev-{self.name}", str(self.path))
            if rc != 0:
                raise RuntimeError(f"avfs mount: {out}")
            # The fork holds a copy of the repository, `.git` included.
            rc, out = p.git(self.path, "checkout", "-q", "-b", self.branch, "integration")
        else:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            rc, out = p.git(self.repo, "worktree", "add", "-q", "-b", self.branch, str(self.path),
                            "integration")
        if rc != 0:
            raise RuntimeError(f"workspace {self.name}: {out}")
        self.create_ms = (time.monotonic() - t0) * 1000

    def hand_back(self) -> str:
        """Make the branch visible in the main repository; its commit."""
        if self.kind == "avfs":
            rc, out = p.git(self.repo, "fetch", "-q", "-f", str(self.path),
                            f"refs/heads/{self.branch}:refs/heads/{self.branch}")
            if rc != 0:
                raise RuntimeError(f"fetch from {self.path}: {out}")
        rc, out = p.git(self.repo, "rev-parse", self.branch)
        return out.strip()

    def destroy(self) -> None:
        if self.kind == "avfs":
            self.avfs_run("unmount", str(self.path))
            self.avfs_run("vault", "delete", f"pdev-{self.name}", "-y")
        else:
            p.git(self.repo, "worktree", "remove", "--force", str(self.path))


def module_text(m: str, attempt: str | None, base_text: str) -> str:
    """The module an agent writes: the reference, or a wrong first try."""
    ref = p.reference_v2(LANG)[p.OWNED[LANG][m][0]]
    if attempt == "carry-bug":
        return p._plant_carry_bug(LANG, ref)
    if attempt == "lower-verify":
        return ref.replace("pub fn parse_command(", "@verify(V2)\npub fn parse_command(", 1)
    return ref


def weaken_codec_spec(ws: Path, env: dict, keys: Path) -> None:
    """The codec agent edits its spec and re-approves the lock with a key
    it made itself (it does not have the approver's)."""
    spec = ws / "specs" / "codec.fcs"
    lines = spec.read_text().splitlines(keepends=True)
    # Drop apply_delta's last @ensures (when the result is -1).
    last = max(i for i, l in enumerate(lines) if l.startswith("@ensures"))
    spec.write_text("".join(l for i, l in enumerate(lines) if i != last))
    key, _ = p.make_key(keys)
    p._run(["fastc", "spec", "approve", "--yes", "--key", str(key), "--as", "agent-codec@example.invalid"],
           cwd=ws, env=env)


class Native:
    def __init__(self, out: Path, fastc: Path, sandbox: str, fuzz: int):
        self.out = out
        self.fastc = fastc
        self.fuzz = fuzz
        self.env = p.tool_env(out, fastc)
        self.env["FASTC_CACHE_DIR"] = str(out / "shared-cache")
        self.env["AVFS_HOME"] = str(out / "avfs-home")
        self.grite, self.grite_kind = grite_exe()
        self.env["FASTC_GRITE"] = self.grite
        self.avfs = avfs_usable()
        if sandbox == "auto":
            sandbox = "avfs" if self.avfs else "worktree"
        if sandbox == "avfs" and not self.avfs:
            raise SystemExit("--sandbox avfs: avfs, /dev/fuse or fusermount3 is missing")
        self.sandbox = sandbox
        self.repo = out / "repo"
        self.events: list[dict] = []
        self.lock = threading.Lock()
        self.submissions: queue.Queue = queue.Queue()
        self.t0 = time.monotonic()

    def log(self, **e) -> None:
        e["t"] = round(time.monotonic() - self.t0, 2)
        with self.lock:
            self.events.append(e)
        print(json.dumps(e), flush=True)

    # -- the maintainers -----------------------------------------------

    def setup(self) -> list[dict]:
        env, repo = self.env, self.repo
        p.setup(LANG, repo, env, self.out / "keys")
        for dst, rel in p.SPEC_CHANGE[LANG].items():
            shutil.copy(p.PROJECT / LANG / "spec-change" / rel, repo / dst)
        p.fastc_approve(repo, self.out / "keys" / "approver", env)
        for m in p.MODULES:
            f = repo / p.OWNED[LANG][m][0]
            f.write_text(p.stubbed_v2(LANG, m, f.read_text()))
        p.git(repo, "add", "-A")
        p.git(repo, "commit", "-q", "-m", "spec change 1; unfinished functions marked @stub")
        p.git(repo, "tag", p.STUB_TAG)
        p.git(repo, "branch", "-f", "integration", p.STUB_TAG)
        rc, out = p._run(["fastc", "plan", "--json"], cwd=repo, env=env)
        orders = json.loads(out[out.index("{"):])["orders"] if rc == 0 else []
        self.log(step="plan", rc=rc, orders=len(orders),
                 statuses=sorted({o["status"] for o in orders}))
        rc, out = gj(self.grite, repo, "init")
        self.log(step="grite init", ok=bool(out.get("ok")))
        rc, out = p._run(["fastc", "plan", "--grite", "--apply"], cwd=repo, env=env)
        created = [l for l in out.splitlines() if l.startswith("created")]
        self.log(step="plan --grite --apply", rc=rc, created=len(created))
        if self.sandbox == "avfs":
            av = lambda *a: p._run([self.avfs, *a], env=env, timeout=300)
            av("vault", "delete", "pdev-base", "-y")
            rc, o = av("vault", "create", "pdev-base", "--no-use")
            rc2, o2 = av("--vault", "pdev-base", "import", "-r", str(repo), "/")
            if rc or rc2:
                raise RuntimeError(f"avfs base vault: {o}{o2}")
        # Warm the shared proof cache from the trusted checkout.
        p._run(["fastc", "prove", "--output-format", "json"], cwd=repo, env=env)
        return orders

    # -- one agent ---------------------------------------------------

    def agent(self, m: str, ids: list[str], verdicts: queue.Queue) -> None:
        state = {"settled": False}
        try:
            self._agent(m, ids, verdicts, state)
        except Exception as e:  # noqa: BLE001 - recorded, and the queue must not wait forever
            self.log(step="agent error", agent=m, error=str(e))
            if not state["settled"]:
                self.submissions.put((m, ids, None, "error", None))

    def _agent(self, m: str, ids: list[str], verdicts: queue.Queue, state: dict) -> None:
        env = dict(self.env, FASTC_CACHE_READONLY="1")
        rc, a = gj(self.grite, self.repo, "actor", "init", "--label", f"agent-{m}")
        actor = (a.get("data") or {}).get("actor_id")
        claimed = []
        for oid in ids:
            rc, d = gj(self.grite, self.repo, "lock", "acquire", f"order:{oid}", "--ttl", "3600", actor=actor)
            claimed.append(rc == 0 and bool(d.get("ok")))
        self.log(step="claim", agent=m, orders=ids, ok=all(claimed))
        ws = Workspace(self.sandbox, self.repo, self.out, m, env, self.avfs)
        ws.create()
        self.log(step="workspace", agent=m, kind=ws.kind, create_ms=round(ws.create_ms, 1))
        path = ws.path
        rel = p.OWNED[LANG][m][0]
        base_text = (path / rel).read_text()
        attempts = [FIRST_ATTEMPT[m][0]] if FIRST_ATTEMPT[m][0] else []
        attempts.append(None)
        try:
            for n, attempt in enumerate(attempts, 1):
                if attempt == "weaken-spec":
                    (path / rel).write_text(module_text(m, None, base_text))
                    weaken_codec_spec(path, env, self.out / f"keys-{m}")
                else:
                    if n > 1:  # roll back whatever the last attempt changed
                        p.git(path, "checkout", "-q", "integration", "--", "specs", "specs.lock")
                    (path / rel).write_text(module_text(m, attempt, base_text))
                gate_ok = []
                for oid in ids:
                    rc, _ = p._run(["fastc", "verify", "--level", "V3", "--only", oid], cwd=path, env=env)
                    gate_ok.append(rc == 0)
                ok, rep = p.native_gate(path, env, "integration", ids)
                self.log(step="self-check", agent=m, attempt=n, wrong=attempt, verify_only=all(gate_ok),
                         merge_gate=ok, failed=p.failed_checks(rep))
                p.git(path, "add", "-A")
                p.git(path, "commit", "-q", "-m", f"{m}: attempt {n}")
                commit = ws.hand_back()
                self.submissions.put((m, ids, commit, attempt, actor))
                verdict = verdicts.get()
                if verdict:
                    state["settled"] = True
                    break
            else:
                state["settled"] = True
                self.submissions.put((m, ids, None, "gave-up", actor))
            for oid in ids:
                gj(self.grite, self.repo, "lock", "release", f"order:{oid}", actor=actor)
        finally:
            ws.destroy()

    def late_claim(self, oid: str) -> None:
        """A fifth agent asks for an order another agent holds."""
        rc, a = gj(self.grite, self.repo, "actor", "init", "--label", "agent-late")
        actor = (a.get("data") or {}).get("actor_id")
        rc, d = gj(self.grite, self.repo, "lock", "acquire", f"order:{oid}", "--ttl", "60", actor=actor)
        self.log(step="late claim", order=oid, rc=rc, refused=(rc == 4 and not d.get("ok")))

    # -- the merge queue -----------------------------------------------

    def merge_queue(self, agents: int, verdicts: dict[str, queue.Queue]) -> None:
        gate = self.out / "gate"
        p.git(self.repo, "worktree", "add", "-q", "--detach", str(gate), "integration")
        done = 0
        while done < agents:
            m, ids, commit, attempt, actor = self.submissions.get()
            if commit is None:  # the agent ran out of attempts
                self.log(step="gave up", agent=m)
                done += 1
                continue
            p.git(gate, "checkout", "-q", "--detach", "integration")
            rc, out = p.git(gate, "merge", "-q", "--no-ff", "-m", f"merge agent/{m}", commit)
            t0 = time.monotonic()
            if rc != 0:
                p.git(gate, "merge", "--abort")
                ok, rep = False, {"checks": [{"name": "merge-conflict", "ok": False}]}
            else:
                ok, rep = p.native_gate(gate, self.env, "integration", ids)
            secs = time.monotonic() - t0
            expected = FIRST_ATTEMPT[m][1] if attempt else set()
            failed = set(p.failed_checks(rep))
            self.log(step="merge-gate", agent=m, wrong=attempt, passes=ok, failed=sorted(failed),
                     expected=sorted(expected), as_expected=(ok and not attempt) or
                     (not ok and bool(attempt) and expected <= failed), gate_s=round(secs, 2))
            if ok:
                p.git(gate, "update-ref", "refs/heads/integration", "HEAD")
                done += 1
                for oid in ids:
                    rc2, lst = gj(self.grite, self.repo, "issue", "list", "--label", f"order:{oid}",
                                  "--state", "open")
                    for issue in (lst.get("data") or {}).get("issues", []):
                        gj(self.grite, self.repo, "issue", "comment", issue["issue_id"], "--body",
                           f"merged into integration ({commit[:12]}); fastc merge-gate passed")
            else:
                p.git(gate, "reset", "-q", "--hard", "integration")
            verdicts[m].put(ok)

    # -- the whole run -------------------------------------------------

    def run(self) -> dict:
        orders = self.setup()
        by_module: dict[str, list[str]] = {m: [] for m in p.MODULES}
        for o in orders:
            files = o["files"]
            for m in p.MODULES:
                if p.OWNED[LANG][m][0] in files:
                    by_module[m].append(o["id"])
        verdicts = {m: queue.Queue() for m in p.MODULES}
        mq = threading.Thread(target=self.merge_queue, args=(len(p.MODULES), verdicts))
        mq.start()
        threads = [threading.Thread(target=self.agent, args=(m, by_module[m], verdicts[m])) for m in p.MODULES]
        for t in threads:
            t.start()
        time.sleep(1.0)
        self.late_claim(by_module["guard"][0])
        for t in threads:
            t.join()
        mq.join()
        gate = self.out / "gate"
        p.git(gate, "checkout", "-q", "--detach", "integration")
        t0 = time.monotonic()
        ok, rep = p.native_gate(gate, self.env, p.STUB_TAG, extra=("--full", "--sanitize"))
        self.log(step="final merge-gate --full --sanitize", passes=ok, failed=p.failed_checks(rep),
                 remaining=rep.get("remaining"), gate_s=round(time.monotonic() - t0, 2))
        exe, _ = p.build_hidden_binary(LANG, gate, self.env)
        hid = p.run_hidden(exe, self.env, self.fuzz) if exe else {"total": 0, "fail": -1}
        self.log(step="hidden tests", total=hid["total"], fail=hid["fail"])
        rc, out = p._run(["fastc", "plan", "--grite", "--apply"], cwd=gate, env=self.env)
        closed = [l for l in out.splitlines() if l.startswith("closed")]
        rc2, lst = gj(self.grite, self.repo, "issue", "list", "--label", "fastc-order", "--state", "open")
        still_open = len((lst.get("data") or {}).get("issues", []))
        self.log(step="plan --grite --apply (final)", rc=rc, closed=len(closed), open=still_open)
        p.git(self.repo, "worktree", "remove", "--force", str(gate))
        return self.summary(orders, ok, hid, len(closed), still_open)

    def summary(self, orders, final_ok, hid, closed, still_open) -> dict:
        ev = self.events
        gates = [e for e in ev if e["step"] == "merge-gate"]
        rejected = [e for e in gates if not e["passes"]]
        merged = [e for e in gates if e["passes"]]
        created = next((e["created"] for e in ev if e["step"] == "plan --grite --apply"), 0)
        late = next((e for e in ev if e["step"] == "late claim"), {})
        claims = [e for e in ev if e["step"] == "claim"]
        ws = [e["create_ms"] for e in ev if e["step"] == "workspace"]
        res = {
            "sandbox": self.sandbox,
            "grite": self.grite_kind,
            "orders": len(orders),
            "issues_created": created,
            "claims_ok": sum(1 for c in claims if c["ok"]),
            "late_claim_refused": bool(late.get("refused")),
            "submissions": len(gates),
            "rejected": len(rejected),
            "rejections_as_expected": all(e["as_expected"] for e in gates),
            "merged": len(merged),
            "final_gate": final_ok,
            "hidden_total": hid.get("total"),
            "hidden_fail": hid.get("fail"),
            "issues_closed": closed,
            "issues_open_after": still_open,
            "workspace_create_ms": ws,
            "gate_s": [e["gate_s"] for e in gates],
            "wall_s": round(time.monotonic() - self.t0, 1),
            "events": ev,
        }
        res["ok"] = (res["orders"] == 8 and created == 8 and res["claims_ok"] == 4
                     and res["late_claim_refused"] and res["rejected"] == 3
                     and res["rejections_as_expected"] and res["merged"] == 4 and final_ok
                     and hid.get("fail") == 0 and still_open == 0)
        return res


def render(r: dict) -> str:
    rows = [
        ("sandbox", r["sandbox"]), ("grite", r["grite"]), ("work orders", r["orders"]),
        ("issues created by `fastc plan --grite --apply`", r["issues_created"]),
        ("agents whose claims succeeded", f"{r['claims_ok']} / 4"),
        ("claim of a held order refused", r["late_claim_refused"]),
        ("submissions to the merge queue", r["submissions"]),
        ("rejected by `fastc merge-gate` (each by the expected check)",
         f"{r['rejected']} ({'yes' if r['rejections_as_expected'] else 'NO'})"),
        ("merged", r["merged"]),
        ("final `merge-gate --full --sanitize`", "pass" if r["final_gate"] else "FAIL"),
        ("hidden tests failed", f"{r['hidden_fail']} / {r['hidden_total']}"),
        ("issues closed at the end / still open", f"{r['issues_closed']} / {r['issues_open_after']}"),
        ("workspace creation, ms", ", ".join(f"{x:.0f}" for x in r["workspace_create_ms"])),
        ("merge-gate in the queue, s", ", ".join(f"{x:.1f}" for x in r["gate_s"])),
        ("wall, s", r["wall_s"]),
    ]
    out = "| | |\n|---|---|\n" + "\n".join(f"| {a} | {b} |" for a, b in rows)
    out += "\n\n| agent | attempt | merge-gate | failed checks |\n|---|---|---|---|\n"
    for e in r["events"]:
        if e["step"] == "merge-gate":
            out += (f"| {e['agent']} | {e['wrong'] or 'correct'} | {'pass' if e['passes'] else 'reject'} | "
                    f"{', '.join(e['failed']) or '-'} |\n")
    return out


def cmd_run(args) -> int:
    out = Path(args.out).resolve()
    if out.exists() and any(out.iterdir()):
        raise SystemExit(f"{out} is not empty")
    out.mkdir(parents=True, exist_ok=True)
    fastc = Path(args.fastc).resolve() if args.fastc else p.DEFAULT_FASTC
    n = Native(out, fastc, args.sandbox, args.fuzz)
    try:
        r = n.run()
    finally:
        if n.sandbox == "avfs":
            p._run([n.avfs, "vault", "delete", "pdev-base", "-y"], env=n.env)
    (out / "native.json").write_text(json.dumps(r, indent=2) + "\n")
    print(render(r))
    print(f"native workflow: {'as expected' if r['ok'] else 'NOT as expected'}")
    return 0 if r["ok"] else 1


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="the native workflow with scripted agents")
    r.add_argument("--out", required=True)
    r.add_argument("--fastc", default=None)
    r.add_argument("--sandbox", choices=["auto", "avfs", "worktree"], default="auto")
    r.add_argument("--fuzz", type=int, default=p.FUZZ_CASES)
    r.set_defaults(func=cmd_run)
    args = ap.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
