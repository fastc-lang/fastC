#!/usr/bin/env python3
"""LSP latency on a scale fixture (#231): time from `didChange` to the
`publishDiagnostics` of that version, and to the `fastc/proved`
notification (the background proof, after the server's debounce, set to
0 here).

Usage: lsp_latency.py --lsp target/release/fastc-lsp --file FIXTURE/src/main.fc
                      [--runs 3]

Each run sends a new version of the file with one function body edited
(a distinct edit per run), so neither the check nor the proof is a no-op.
Prints JSON: {"open_check_s", "open_prove_s", "check_s": [...],
"prove_s": [...], "errors": [...]}. A document with errors is not proven
(the server proves only what checks), so its prove times are missing and
"first_error" shows what the server reported.
"""
import argparse
import json
import os
import subprocess
import sys
import time


class Client:
    def __init__(self, cmd, root):
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, cwd=root)
        self.next_id = 1

    def send(self, msg):
        body = json.dumps(msg).encode()
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.p.stdin.flush()

    def request(self, method, params):
        self.send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        self.next_id += 1

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def read(self):
        length = None
        while True:
            line = self.p.stdout.readline()
            if not line:
                sys.exit("server exited")
            line = line.strip()
            if not line:
                break
            if line.lower().startswith(b"content-length:"):
                length = int(line.split(b":")[1])
        msg = json.loads(self.p.stdout.read(length))
        if "id" in msg and "method" in msg:  # server request: answer it
            self.send({"jsonrpc": "2.0", "id": msg["id"], "result": None})
        return msg

    def wait(self, pred, timeout=600):
        start = time.perf_counter()
        while time.perf_counter() - start < timeout:
            msg = self.read()
            if pred(msg):
                return msg
        sys.exit("timed out")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--lsp", required=True)
    ap.add_argument("--file", required=True)
    ap.add_argument("--runs", type=int, default=3)
    args = ap.parse_args()
    path = os.path.abspath(args.file)
    root = os.path.dirname(os.path.dirname(path))
    uri = "file://" + path
    text = open(path).read()
    c = Client([os.path.abspath(args.lsp)], root)
    c.request("initialize", {"processId": os.getpid(), "rootUri": "file://" + root,
                             "capabilities": {},
                             "initializationOptions": {"prove": True, "proveDebounceMs": 0}})
    c.wait(lambda m: m.get("id") == 1)
    c.notify("initialized", {})

    def diags(version):
        return lambda m: (m.get("method") == "textDocument/publishDiagnostics"
                          and m["params"]["uri"] == uri
                          and m["params"].get("version") == version)

    def proved(version):
        return lambda m: (m.get("method") == "fastc/proved"
                          and m["params"].get("version") == version)

    t = time.perf_counter()
    c.notify("textDocument/didOpen", {"textDocument": {
        "uri": uri, "languageId": "fastc", "version": 1, "text": text}})
    def errors(msg):
        return [d for d in msg["params"]["diagnostics"] if d.get("severity") == 1]

    first = c.wait(diags(1))
    out = {"open_check_s": round(time.perf_counter() - t, 3),
           "open_errors": len(errors(first))}
    if errors(first):
        # The server proves only a document that checks; report what it
        # said instead.
        out["first_error"] = errors(first)[0]["message"]
    else:
        c.wait(proved(1))
        out["open_prove_s"] = round(time.perf_counter() - t, 3)
    out["check_s"], out["prove_s"], out["errors"] = [], [], []
    marker = "fn main() -> i32 {\n    let total: i32 = 0;\n"
    for v in range(2, 2 + args.runs):
        if marker in text:  # src/main.fc
            edited = text.replace(marker, marker + f"    total = (total + {v});\n", 1)
        else:  # a module: edit g0_area's body
            edited = text.replace("    return (w * h);",
                                  f"    return (((w * h) + {v}) - {v});", 1)
        t = time.perf_counter()
        c.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": v},
            "contentChanges": [{"text": edited}]})
        m = c.wait(diags(v))
        out["check_s"].append(round(time.perf_counter() - t, 3))
        out["errors"].append(len(errors(m)))
        if not errors(m):
            c.wait(proved(v))
            out["prove_s"].append(round(time.perf_counter() - t, 3))
    c.request("shutdown", None)
    c.notify("exit", None)
    print(json.dumps(out))


if __name__ == "__main__":
    main()
