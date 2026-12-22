#!/usr/bin/env python3
"""Turn run.py JSON (one or more files, e.g. before and after) into the
markdown tables and text plots of RESULTS.md.

Usage: report.py after.json [--before before.json]
"""
import argparse
import json

ROWS = [
    ("check_cold", "`fastc check`, cold"),
    ("check_noop", "`fastc check`, no-op re-run"),
    ("check_body", "`fastc check` after a body edit"),
    ("check_contract", "`fastc check` after a contract edit"),
    ("prove_cold", "`fastc prove`, cold caches"),
    ("prove_noop", "`fastc prove`, no-op (warm caches)"),
    ("prove_body", "`fastc prove` after a body edit"),
    ("prove_contract", "`fastc prove` after a contract edit"),
    ("build_cold", "`fastc build --level V3` (fastC only), cold"),
    ("cc_O0", "C compiler on the output, `-O0`"),
    ("cc_O2", "C compiler on the output, `-O2`"),
    ("build_noop_cc", "no-op `fastc build --level V3 --cc`"),
    ("build_body", "`fastc build --level V3` after a body edit"),
    ("build_contract", "`fastc build --level V3` after a contract edit"),
]


def fmt(v):
    return f"{v:.2f}" if v < 10 else f"{v:.1f}"


def table(data, before=None, key="s"):
    sizes = list(data["sizes"])
    head = "| Measurement | " + " | ".join(sizes) + " |"
    out = [head, "|---|" + "---:|" * len(sizes)]
    for k, label in ROWS:
        cells = []
        for s in sizes:
            r = data["sizes"][s].get(k)
            if not r:
                cells.append("")
                continue
            cell = fmt(r[key])
            if before and s in before["sizes"] and k in before["sizes"][s]:
                cell = f"{fmt(before['sizes'][s][k][key])} → {cell}"
            cells.append(cell)
        out.append(f"| {label} | " + " | ".join(cells) + " |")
    def rss(d, s):
        r = d["sizes"][s]
        return round(max(v["rss_mb"] for k, v in r.items()
                         if isinstance(v, dict) and "rss_mb" in v and not k.startswith("cc_")))

    cells = []
    for s in sizes:
        cell = str(rss(data, s))
        if before and s in before["sizes"]:
            cell = f"{rss(before, s)} → {cell}"
        cells.append(cell)
    out.append("| peak RSS of fastc (MB) | " + " | ".join(cells) + " |")
    out.append("| emitted C (MB / K lines) | " + " | ".join(
        f"{data['sizes'][s]['c_bytes'] / 1e6:.1f} / {data['sizes'][s]['c_lines'] // 1000}"
        for s in sizes) + " |")
    out.append("| lines / modules | " + " | ".join(
        f"{data['sizes'][s]['lines']} / {data['sizes'][s]['modules']}" for s in sizes) + " |")
    return "\n".join(out)


def bars(data, keys, width=50):
    sizes = list(data["sizes"])
    vals = [(s, k, data["sizes"][s][k]["s"]) for k in keys for s in sizes
            if k in data["sizes"][s]]
    top = max(v for _, _, v in vals) or 1
    out = []
    for k in keys:
        out.append(k)
        for s in sizes:
            v = data["sizes"][s][k]["s"]
            out.append(f"  {s:>5} {'#' * max(1, round(v / top * width)):<{width}} {fmt(v)} s")
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("after")
    ap.add_argument("--before")
    args = ap.parse_args()
    after = json.load(open(args.after))
    before = json.load(open(args.before)) if args.before else None
    print("Wall clock, seconds (min of runs):\n")
    print(table(after, before))
    print("\nCPU time (user + sys), seconds (min of runs):\n")
    print(table(after, before, key="cpu_s"))
    print("\n```text")
    print(bars(after, ["check_cold", "prove_noop", "prove_contract", "build_cold", "cc_O0"]))
    print("```")


if __name__ == "__main__":
    main()
