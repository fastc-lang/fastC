#!/usr/bin/env python3
"""A stand-in for grite (https://github.com/tokenshore/grite) for offline
tests and CI, where grite is not installed.

It implements only what the parallel-dev benchmark and fastC's
`fastc plan --grite --apply` use, with grite 0.5.4's command syntax, JSON
envelope (`{"schema_version": 1, "ok": ..., "data" | "error": ...}`) and
exit codes (4 for a lock held by another actor):

    grite init
    grite actor init --label L
    grite issue create --title T [--body B] [--label L]...
    grite issue list [--label L] [--state open|closed]
    grite issue show ID
    grite issue comment ID --body B
    grite issue close ID
    grite issue label add ID --label L
    grite lock acquire RESOURCE [--ttl SECONDS]
    grite lock release RESOURCE
    grite lock status

Global flags (`--json`, `--quiet`, `--no-daemon`, `--actor ID`) are
accepted anywhere. State lives in the repository's git common directory
(`grite-stub.json`), so git worktrees share it and a copied `.git` (an
agentvfs fork) does not, as with grite itself. Writes take an exclusive
file lock. Standard library only.
"""

from __future__ import annotations

import fcntl
import json
import os
import subprocess
import sys
import time
import uuid
from pathlib import Path


def out(ok: bool, payload: dict, code: int = 0) -> int:
    body = {"schema_version": 1, "ok": ok}
    body["data" if ok else "error"] = payload
    print(json.dumps(body, indent=2))
    return code


def error(code: str, message: str, exit_code: int = 1) -> int:
    return out(False, {"code": code, "message": message}, exit_code)


def state_path() -> Path:
    p = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                       capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit(error("not_a_repo", "not a git repository"))
    return Path(p.stdout.strip()) / "grite-stub.json"


def take(args: list[str], flag: str, many: bool = False):
    """Remove `flag VALUE` (every occurrence when `many`) from args."""
    vals = []
    while flag in args:
        i = args.index(flag)
        if i + 1 >= len(args):
            raise SystemExit(error("usage", f"{flag} needs a value"))
        vals.append(args[i + 1])
        del args[i:i + 2]
        if not many:
            break
    return vals if many else (vals[0] if vals else None)


def main(argv: list[str]) -> int:
    args = list(argv)
    for f in ("--json", "--quiet", "--no-daemon"):
        while f in args:
            args.remove(f)
    actor = take(args, "--actor")
    path = state_path()
    with open(path.with_suffix(".lock"), "a+") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        state = json.loads(path.read_text()) if path.exists() else \
            {"actors": [], "default_actor": None, "issues": {}, "locks": {}}
        if state["default_actor"] is None:
            state["default_actor"] = uuid.uuid4().hex
            state["actors"].append({"actor_id": state["default_actor"], "label": None})
        actor = actor or state["default_actor"]
        rc = run(args, state, actor)
        path.write_text(json.dumps(state, indent=1))
        return rc


def run(args: list[str], state: dict, actor: str) -> int:
    now = int(time.time() * 1000)
    cmd = args[:2]
    if args[:1] == ["init"]:
        return out(True, {"actor_id": state["default_actor"]})
    if cmd == ["actor", "init"]:
        label = take(args, "--label")
        a = {"actor_id": uuid.uuid4().hex, "label": label}
        state["actors"].append(a)
        return out(True, a)
    if cmd == ["issue", "create"]:
        title = take(args, "--title")
        if not title:
            return error("usage", "--title is required")
        iid = uuid.uuid4().hex
        state["issues"][iid] = {
            "issue_id": iid, "title": title, "body": take(args, "--body") or "",
            "labels": sorted(set(take(args, "--label", many=True))), "state": "open",
            "comments": [], "created_ts": now, "updated_ts": now, "author": actor,
        }
        return out(True, {"issue_id": iid, "event_id": uuid.uuid4().hex})
    if cmd == ["issue", "list"]:
        label, st = take(args, "--label"), take(args, "--state")
        issues = [
            {k: v for k, v in i.items() if k not in ("body", "comments")}
            | {"comment_count": len(i["comments"])}
            for i in state["issues"].values()
            if (label is None or label in i["labels"]) and (st is None or i["state"] == st)
        ]
        issues.sort(key=lambda i: i["created_ts"])
        return out(True, {"issues": issues, "total": len(issues)})
    if args[:1] == ["issue"] and len(args) >= 3:
        sub = args[1]
        if sub == "label" and args[2:3] == ["add"]:
            label = take(args, "--label")
            iid = args[3] if len(args) > 3 else None
        else:
            iid = args[2]
        issue = state["issues"].get(iid or "")
        if issue is None:
            return error("not_found", f"issue {iid} not found", 3)
        issue["updated_ts"] = now
        if sub == "show":
            return out(True, {"issue": issue})
        if sub == "comment":
            issue["comments"].append({"author": actor, "body": take(args, "--body") or "", "ts": now})
            return out(True, {"issue_id": iid})
        if sub in ("close", "reopen"):
            issue["state"] = "closed" if sub == "close" else "open"
            return out(True, {"issue_id": iid, "state": issue["state"]})
        if sub == "label":
            issue["labels"] = sorted(set(issue["labels"]) | {label})
            return out(True, {"issue_id": iid})
    if cmd == ["lock", "acquire"] and len(args) >= 3:
        res, ttl = args[2], int(take(args, "--ttl") or 300)
        held = state["locks"].get(res)
        if held and held["owner"] != actor and held["expires_unix_ms"] > now:
            left = (held["expires_unix_ms"] - now) // 1000
            return error("conflict", f"conflict: Lock on {res} is held by {held['owner']} "
                         f"(expires in {left}s)", 4)
        state["locks"][res] = {"resource": res, "owner": actor, "expires_unix_ms": now + ttl * 1000,
                               "ttl_seconds": ttl}
        return out(True, state["locks"][res])
    if cmd == ["lock", "release"] and len(args) >= 3:
        res = args[2]
        held = state["locks"].get(res)
        if held and held["owner"] != actor:
            return error("conflict", f"conflict: Lock on {res} is held by {held['owner']}", 4)
        state["locks"].pop(res, None)
        return out(True, {"resource": res, "released": True})
    if cmd == ["lock", "status"]:
        locks = [dict(l, expired=l["expires_unix_ms"] <= now) for l in state["locks"].values()]
        return out(True, {"locks": locks, "total": len(locks)})
    return error("usage", f"grite stub: unsupported command: {' '.join(args)}", 2)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
