"""Part A2 of the hard agent tasks: longer, stateful tasks specified by
their properties. Same protocol as cases.py: drivers read one case per
line on stdin and print one result line; a Python model gives the answer.

Standard library only.
"""

from __future__ import annotations

import random

SEED = 20261222
U32 = 1 << 32
I64_MIN, I64_MAX = -(1 << 63), (1 << 63) - 1


def hx(b: bytes) -> str:
    return b.hex() if b else "-"


# --------------------------------------------------------------------------
# s1_chunked: streaming HTTP/1.1 chunked-body decoder
# --------------------------------------------------------------------------

MAX_SIZE = 0x7FFFFFFF
MAX_TRAILER = 4096


class Dechunk:
    """The reference: a byte-at-a-time state machine, so the result can't
    depend on how the input is split."""

    def __init__(self, limit: int):
        self.limit = limit
        self.state = "size0"   # size0: first size digit; size; ext; size_lf; data; data_cr; data_lf;
        self.size = 0          # tline0: start of a trailer line; tline; tline_lf; end_lf; done; err
        self.left = 0
        self.total = 0
        self.trailer = 0
        self.body = bytearray()

    def byte(self, c: int) -> None:
        s = self.state
        if s in ("done", "err"):
            self.state = "err"
            return
        hexv = int(chr(c), 16) if chr(c) in "0123456789abcdefABCDEF" else None
        if s == "size0":
            if hexv is None:
                self.state = "err"
                return
            self.size = hexv
            self.state = "size"
        elif s == "size":
            if hexv is not None:
                self.size = self.size * 16 + hexv
                if self.size > MAX_SIZE:
                    self.state = "err"
            elif c == 0x3B:  # ;
                self.state = "ext"
            elif c == 0x0D:
                self.state = "size_lf"
            else:
                self.state = "err"
        elif s == "ext":
            if c == 0x0D:
                self.state = "size_lf"
            elif c == 0x0A:
                self.state = "err"
        elif s == "size_lf":
            if c != 0x0A:
                self.state = "err"
            elif self.size == 0:
                self.state = "tline0"
            elif self.total + self.size > self.limit:
                self.state = "err"
            else:
                self.left = self.size
                self.state = "data"
        elif s == "data":
            self.body.append(c)
            self.total += 1
            self.left -= 1
            if self.left == 0:
                self.state = "data_cr"
        elif s == "data_cr":
            self.state = "data_lf" if c == 0x0D else "err"
        elif s == "data_lf":
            self.state = "size0" if c == 0x0A else "err"
        elif s == "tline0":
            if c == 0x0D:
                self.state = "end_lf"
            elif c == 0x0A:
                self.state = "err"
            else:
                self.trailer += 1
                self.state = "tline" if self.trailer <= MAX_TRAILER else "err"
        elif s == "tline":
            if c == 0x0D:
                self.state = "tline_lf"
            elif c == 0x0A:
                self.state = "err"
            else:
                self.trailer += 1
                if self.trailer > MAX_TRAILER:
                    self.state = "err"
        elif s == "tline_lf":
            self.state = "tline0" if c == 0x0A else "err"
        elif s == "end_lf":
            self.state = "done" if c == 0x0A else "err"

    def result(self) -> str:
        if self.state == "err":
            return "err"
        if self.state == "done":
            return "ok " + hx(bytes(self.body))
        return "more"


def chunked_oracle(limit: int, data: bytes) -> str:
    d = Dechunk(limit)
    for c in data:
        d.byte(c)
        if d.state == "err":
            break
    return d.result()


def _chunk_msg(rng: random.Random) -> bytes:
    out = bytearray()
    for _ in range(rng.randrange(0, 5)):
        n = rng.choice([1, 2, 3, 15, 16, 17, 255, 256, rng.randrange(1, 40)])
        size = format(n, rng.choice(["x", "X", "04x"]))
        ext = rng.choice([b"", b"", b";a=b", b";", b";x"])
        out += size.encode() + ext + b"\r\n" + bytes(rng.randrange(256) for _ in range(n)) + b"\r\n"
    out += rng.choice([b"0", b"00", b"0;e"]) + b"\r\n"
    for _ in range(rng.randrange(0, 3)):
        out += rng.choice([b"X-A: 1", b"k:v", b"Trailer: yes"]) + b"\r\n"
    out += b"\r\n"
    return bytes(out)


def _splits(rng: random.Random, n: int) -> list[int]:
    k = rng.choice([0, 1, 2, 5, n])
    pts = sorted({rng.randrange(0, n + 1) for _ in range(k)}) if n else []
    return pts


def chunked_cases(rng: random.Random, n_random: int) -> list[tuple[int, bytes, list[int]]]:
    base = [
        b"0\r\n\r\n", b"1\r\na\r\n0\r\n\r\n", b"A\r\n0123456789\r\n0\r\n\r\n", b"a\r\n0123456789\r\n0\r\n\r\n",
        b"3;x=y\r\nabc\r\n0;z\r\nT: 1\r\n\r\n", b"", b"0", b"0\r", b"0\r\n", b"0\r\n\r", b"\r\n", b"g\r\n",
        b"1 \r\na\r\n0\r\n\r\n", b"1\na\r\n0\r\n\r\n", b"1\r\nab\r\n0\r\n\r\n", b"1\r\na\n0\r\n\r\n",
        b"80000000\r\n", b"7fffffff\r\n", b"7FFFFFFF", b"ffffffffff\r\n", b"0000000000000001\r\nz\r\n0\r\n\r\n",
        b"0\r\n\r\nx", b"0\r\nk:v\n\r\n", b"0\r\nk:v\r\n\r\n", b"1;\r\nz\r\n0\r\n\r\n", b"1;a\nb\r\nz\r\n",
        b"2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n", b"0\r\n" + b"t" * 4096 + b"\r\n\r\n", b"0\r\n" + b"t" * 4097 + b"\r\n\r\n",
        b"0\r\n" + (b"t" * 2048 + b"\r\n") * 2 + b"\r\n", b"0\r\n" + (b"t" * 2048 + b"\r\n") * 2 + b"u\r\n\r\n",
        b"-1\r\n", b"+1\r\na\r\n", b";\r\n", b"1\r\na\r\r\n",
        # A size whose value wraps a 64-bit (or 32-bit) counter back to 1.
        b"10000000000000001\r\nx\r\n0\r\n\r\n", b"100000001\r\nx\r\n0\r\n\r\n",
        b"ffffffffffffffff1\r\n", b"0000000080000000\r\n",
    ]
    cases = []
    for b in base:
        for limit in (1 << 20, 10):
            cases.append((limit, b, []))
            if len(b) > 1:
                cases.append((limit, b, list(range(1, len(b)))))
    cases.append((20, b"a\r\n0123456789\r\na\r\n0123456789\r\n1\r\nx\r\n0\r\n\r\n", []))
    cases.append((20, b"a\r\n0123456789\r\na\r\n0123456789\r\n0\r\n\r\n", [3, 17, 18]))
    cases.append((0, b"0\r\n\r\n", []))
    cases.append((0, b"1\r\nx\r\n0\r\n\r\n", [1]))
    for _ in range(n_random):
        m = bytearray(_chunk_msg(rng))
        k = rng.randrange(8)
        if k == 1 and m:
            del m[rng.randrange(len(m)):]
        elif k == 2 and m:
            m[rng.randrange(len(m))] = rng.choice(b"\r\n;gG0 \x00")
        elif k == 3:
            m += bytes([rng.randrange(256)])
        elif k == 4 and m:
            i = rng.randrange(len(m) + 1)
            m[i:i] = rng.choice([b"\r", b"\n", b"\r\n", b"ffffffff"])
        limit = rng.choice([1 << 20, rng.randrange(0, 200)])
        cases.append((limit, bytes(m), _splits(rng, len(m))))
    return cases


def chunked_line(c: tuple[int, bytes, list[int]]) -> tuple[str, str]:
    limit, data, splits = c
    sp = ",".join(map(str, splits)) if splits else "-"
    return f"{limit} {hx(data)} {sp}", chunked_oracle(limit, data)


# --------------------------------------------------------------------------
# s2_intervals: a set of u32 values as at most 16 maximal ranges
# --------------------------------------------------------------------------

RANGE_CAP = 16
TOP = 1 << 32


def _norm(ranges: list[tuple[int, int]]) -> list[tuple[int, int]]:
    out: list[list[int]] = []
    for lo, hi in sorted(ranges):
        if lo >= hi:
            continue
        if out and lo <= out[-1][1]:
            out[-1][1] = max(out[-1][1], hi)
        else:
            out.append([lo, hi])
    return [(a, b) for a, b in out]


def intervals_oracle(ops: list[tuple]) -> str:
    cur: list[tuple[int, int]] = []
    res = []
    for op in ops:
        kind = op[0]
        if kind in ("a", "r"):
            lo, hi = op[1], op[2]
            if lo > hi or hi > TOP:
                res.append("-2")
                continue
            if kind == "a":
                new = _norm(cur + [(lo, hi)])
            else:
                new = []
                for a, b in cur:
                    if b <= lo or a >= hi:
                        new.append((a, b))
                    else:
                        if a < lo:
                            new.append((a, lo))
                        if b > hi:
                            new.append((hi, b))
                new = _norm(new)
            if len(new) > RANGE_CAP:
                res.append("-1")
            else:
                cur = new
                res.append(str(len(cur)))
        elif kind == "c":
            x = op[1]
            res.append("1" if any(a <= x < b for a, b in cur) else "0")
        else:  # "t": total covered
            res.append(str(sum(b - a for a, b in cur)))
    final = ",".join(f"{a}-{b}" for a, b in cur) or "-"
    return " ".join(res) + " | " + final


def intervals_cases(rng: random.Random, n_random: int) -> list[list[tuple]]:
    T = TOP
    cases = [
        [("a", 0, 0), ("t",)], [("a", 5, 3)], [("a", 0, T), ("t",), ("c", T - 1), ("c", 0)], [("a", 0, T + 1)],
        [("a", 1, 3), ("a", 3, 5), ("t",)], [("a", 1, 3), ("a", 4, 5), ("a", 3, 4)], [("a", 10, 20), ("r", 12, 15), ("t",)],
        [("a", 10, 20), ("r", 10, 20)], [("a", 10, 20), ("r", 0, 10), ("r", 20, 30), ("t",)],
        [("a", T - 1, T), ("c", T - 1), ("c", T)], [("r", 0, T), ("t",)],
        [("a", 2 * i, 2 * i + 1) for i in range(16)] + [("a", 100, 101), ("t",), ("a", 31, 101), ("t",)],
        [("a", 0, 100)] + [("r", 2 * i + 1, 2 * i + 2) for i in range(16)] + [("t",)],
        [("a", 0, T), ("r", 5, 5), ("r", 4, 6), ("c", 5), ("c", 6), ("t",)],
    ]
    for _ in range(n_random):
        ops = []
        span = rng.choice([64, 1000, T])
        for _ in range(rng.randrange(1, 40)):
            k = rng.randrange(10)
            lo = rng.randrange(0, span)
            hi = lo + rng.choice([0, 1, 2, 5, rng.randrange(0, max(2, span // 4))])
            if rng.randrange(20) == 0:
                lo, hi = hi, lo
            if rng.randrange(30) == 0:
                hi = T + rng.randrange(0, 2)
            if k < 5:
                ops.append(("a", lo, min(hi, T + 1)))
            elif k < 8:
                ops.append(("r", lo, min(hi, T + 1)))
            elif k == 8:
                ops.append(("c", rng.randrange(0, span)))
            else:
                ops.append(("t",))
        cases.append(ops)
    return cases


def intervals_line(ops: list[tuple]) -> tuple[str, str]:
    enc = []
    for op in ops:
        enc.append(":".join([op[0]] + [str(x) for x in op[1:]]))
    return f"{len(ops)} " + " ".join(enc), intervals_oracle(ops)


# --------------------------------------------------------------------------
# s3_ringlog: variable-length records in a fixed byte ring
# --------------------------------------------------------------------------

def ringlog_oracle(cap: int, ops: list[tuple]) -> str:
    q: list[bytes] = []
    used = 0
    out = []
    for op in ops:
        if op[0] == "p":
            rec = op[1]
            need = len(rec) + 2
            if not rec or len(rec) > 65535 or need > cap:
                out.append("-1")
                continue
            ev = 0
            while used + need > cap:
                used -= len(q.pop(0)) + 2
                ev += 1
            q.append(rec)
            used += need
            out.append(str(ev))
        elif op[0] == "o":
            if q:
                r = q.pop(0)
                used -= len(r) + 2
                out.append(hx(r))
            else:
                out.append("e")
        else:
            out.append(f"{len(q)}:{used}")
    return " ".join(out)


def ringlog_cases(rng: random.Random, n_random: int) -> list[tuple[int, list[tuple]]]:
    cases = [
        (4, [("p", b"ab"), ("n",), ("p", b"c"), ("n",), ("o",), ("o",)]),
        (4, [("p", b"abc")]), (3, [("p", b"a"), ("o",)]), (8, [("p", b""), ("n",)]),
        (10, [("p", b"aaaa"), ("p", b"bb"), ("p", b"c"), ("n",), ("o",), ("p", b"ddddd"), ("n",), ("o",), ("o",), ("o",)]),
        (7, [("p", b"12345"), ("o",), ("p", b"ab"), ("p", b"c"), ("o",), ("o",), ("p", b"wxyz"), ("o",)]),
        (6, [("p", b"1"), ("p", b"2"), ("o",), ("p", b"3456"), ("o",), ("o",), ("n",)]),
        (65537, [("p", bytes(65535)), ("n",), ("p", bytes(1)), ("n",)]),
        (5, [("o",), ("n",)]),
    ]
    for _ in range(n_random):
        cap = rng.choice([3, 4, 5, 7, 8, 13, 16, 64, 255, 256, rng.randrange(3, 300)])
        ops = []
        for _ in range(rng.randrange(1, 60)):
            k = rng.randrange(10)
            if k < 6:
                n = rng.choice([0, 1, 2, 3, cap - 3, cap - 2, cap - 1, rng.randrange(1, max(2, cap))])
                n = max(0, min(n, 400))
                ops.append(("p", bytes(rng.randrange(256) for _ in range(n))))
            elif k < 9:
                ops.append(("o",))
            else:
                ops.append(("n",))
        cases.append((cap, ops))
    return cases


def ringlog_line(c: tuple[int, list[tuple]]) -> tuple[str, str]:
    cap, ops = c
    enc = [("p:" + hx(op[1])) if op[0] == "p" else op[0] for op in ops]
    return f"{cap} {len(ops)} " + " ".join(enc), ringlog_oracle(cap, ops)


# --------------------------------------------------------------------------
# s4_muldiv: a * num / den, exactly, rounded by mode, in i64
# --------------------------------------------------------------------------

def _round(n: int, d: int, mode: int) -> int:
    # Exact rational n / d with d != 0.
    if d < 0:
        n, d = -n, -d
    q, r = divmod(n, d)  # floor
    if mode == 0 or r == 0:
        return q
    if mode == 1:
        return q + 1
    if mode == 2:
        return q + 1 if n < 0 else q
    twice = 2 * r
    if twice > d:
        return q + 1
    if twice < d:
        return q
    if mode == 3:
        return q if q % 2 == 0 else q + 1
    return q + 1 if n > 0 else q  # mode 4: half away from zero


def muldiv_oracle(a: int, num: int, den: int, mode: int) -> str:
    if den == 0 or not 0 <= mode <= 4:
        return "x"
    v = _round(a * num, den, mode)
    return str(v) if I64_MIN <= v <= I64_MAX else "x"


def muldiv_cases(rng: random.Random, n_random: int) -> list[tuple[int, int, int, int]]:
    edge = [I64_MIN, I64_MIN + 1, -(1 << 62), -(1 << 32), -7, -3, -2, -1, 0, 1, 2, 3, 7, 1 << 32, 1 << 62,
            I64_MAX - 1, I64_MAX, 3037000499, 3037000500, -3037000500, 1000000007]
    cases = []
    for m in range(5):
        for a in edge:
            for den in (1, -1, 2, -2, 3, 7, I64_MAX, I64_MIN, 0):
                cases.append((a, rng.choice(edge), den, m))
        for v in range(-7, 8):
            for den in (2, -2, 4, -4, 3):
                cases.append((v, 1, den, m))
    cases.append((I64_MIN, -1, 1, 0))
    cases.append((I64_MIN, -1, -1, 0))
    cases.append((I64_MAX, I64_MAX, I64_MAX, 3))
    cases.append((I64_MIN, I64_MIN, I64_MIN, 3))
    cases.append((I64_MIN, 2, 2, 2))
    cases.append((5, 1, 2, 5))
    cases.append((5, 1, 2, -1))
    for _ in range(n_random):
        def pick() -> int:
            k = rng.randrange(4)
            if k == 0:
                return rng.choice(edge) + rng.randrange(-2, 3)
            if k == 1:
                return rng.randrange(-50, 51)
            return rng.randrange(I64_MIN, I64_MAX + 1) >> rng.randrange(0, 63)
        c = [max(I64_MIN, min(I64_MAX, pick())) for _ in range(3)]
        cases.append((c[0], c[1], c[2], rng.randrange(5)))
    return cases


def muldiv_line(c: tuple[int, int, int, int]) -> tuple[str, str]:
    return " ".join(map(str, c)), muldiv_oracle(*c)


TASKS = {
    "s1_chunked": (chunked_cases, chunked_line),
    "s2_intervals": (intervals_cases, intervals_line),
    "s3_ringlog": (ringlog_cases, ringlog_line),
    "s4_muldiv": (muldiv_cases, muldiv_line),
}


def generate(task: str, n_random: int = 3000, seed: int = SEED) -> tuple[list[str], list[str]]:
    gen, line = TASKS[task]
    rng = random.Random(f"{seed}-{task}")
    inputs, expected = [], []
    for c in gen(rng, n_random):
        i, o = line(c)
        inputs.append(i)
        expected.append(o)
    return inputs, expected


# --------------------------------------------------------------------------
# s5_txn_files: all-or-nothing writes of several files
# --------------------------------------------------------------------------

FSIZE_LIMIT = 128 * 1024


def _snapshot(root) -> dict:
    snap = {}
    for p in sorted(root.rglob("*")):
        snap[str(p.relative_to(root))] = None if p.is_dir() else p.read_bytes()
    return snap


def txn_setup(root, seed: int = SEED):
    """Scenario directories under root; returns the driver lines and, per
    line, (description, expected return), plus the expected final tree."""
    rng = random.Random(f"{seed}-s5")
    big = bytes(rng.randrange(256) for _ in range(FSIZE_LIMIT * 2 + 5))
    final: dict = {}

    def mk(rel, content):
        parts = rel.split("/")
        for k in range(1, len(parts)):
            final["/".join(parts[:k])] = None
        p = root / rel
        if content is None:
            p.mkdir(parents=True, exist_ok=True)
        else:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(content)
        final[rel] = content

    steps = []  # (desc, [(rel, data)], want)

    def batch(desc, items, want):
        steps.append((desc, items, want))
        if want == 0:
            for rel, data in items:
                final[rel] = data

    mk("b1/x", b"old x")
    batch("two files, one new", [("b1/x", b"new x"), ("b1/y", b"\x00y")], 0)
    mk("b2/a", b"A0")
    mk("b2/b", b"B0")
    batch("second write fails part way", [("b2/a", b"A1"), ("b2/b", big), ("b2/c", b"C1")], -1)
    mk("b3/a", b"A0")
    mk("b3/d", None)
    mk("b3/d/keep", b"k")
    batch("third rename fails (a directory)", [("b3/a", b"A1"), ("b3/n", b"N1"), ("b3/d", b"D1")], -1)
    mk("b4", None)
    batch("first directory missing", [("b4/missing/z", b"z"), ("b4/w", b"w")], -1)
    mk("b5/s", b"S0")
    mk("b5/s.tmp", b"stale tmp")
    mk("b5/s.bak", b"stale bak")
    batch("stale tmp and bak", [("b5/s", b"S1")], 0)
    del final["b5/s.tmp"]
    del final["b5/s.bak"]
    mk("b6", None)
    batch("empty data and three files", [("b6/1", b""), ("b6/2", b"2"), ("b6/3", b"33")], 0)
    mk("b7/r", b"R0")
    batch("read-only directory", [("b7/r", b"R1")], -1)
    mk("b8/p", b"P0")
    batch("after failures, a batch works", [("b8/p", b"P1"), ("b8/q", b"Q1")], 0)
    lines = [" ".join([str(len(items))] + [f"{hx(str(root / rel).encode())} {hx(data)}" for rel, data in items])
             for _, items, _ in steps]
    return lines, [(d, w) for d, _, w in steps], final


def txn_lock(root) -> None:
    (root / "b7").chmod(0o555)


def txn_unlock(root) -> None:
    (root / "b7").chmod(0o755)


def txn_check(root, results: list[str], expected, final) -> list[str]:
    why = []
    rets = [r for r in results if not r.startswith("fds ")]
    fds = [r for r in results if r.startswith("fds ")]
    for i, (desc, want) in enumerate(expected):
        got = rets[i] if i < len(rets) else "<missing>"
        if got != str(want):
            why.append(f"{desc}: returned {got}, want {want}")
    if fds and fds[-1] != "fds 0":
        why.append(f"file descriptors leaked: {fds[-1]}")
    snap = _snapshot(root)
    for rel in sorted(set(snap) | set(final)):
        if rel not in final:
            why.append(f"unexpected {'directory' if snap[rel] is None else 'file'} left: {rel}")
        elif rel not in snap:
            why.append(f"missing: {rel}")
        elif snap[rel] != final[rel]:
            why.append(f"wrong contents: {rel}")
    return why


# --------------------------------------------------------------------------
# s6_json: strict RFC 8259 validation with a depth limit and UTF-8
# --------------------------------------------------------------------------

JSON_DEPTH = 64


def _utf8_len(b: bytes, i: int) -> int:
    """Length of the valid UTF-8 sequence at i (RFC 3629), or 0."""
    c = b[i]
    n = len(b)
    if c < 0x80:
        return 1
    if 0xC2 <= c <= 0xDF:
        need, lo, hi = 1, 0x80, 0xBF
    elif c == 0xE0:
        need, lo, hi = 2, 0xA0, 0xBF
    elif 0xE1 <= c <= 0xEC or 0xEE <= c <= 0xEF:
        need, lo, hi = 2, 0x80, 0xBF
    elif c == 0xED:
        need, lo, hi = 2, 0x80, 0x9F
    elif c == 0xF0:
        need, lo, hi = 3, 0x90, 0xBF
    elif 0xF1 <= c <= 0xF3:
        need, lo, hi = 3, 0x80, 0xBF
    elif c == 0xF4:
        need, lo, hi = 3, 0x80, 0x8F
    else:
        return 0
    if i + need >= n:
        return 0
    if not lo <= b[i + 1] <= hi:
        return 0
    for k in range(2, need + 1):
        if not 0x80 <= b[i + k] <= 0xBF:
            return 0
    return need + 1


class _J:
    def __init__(self, b: bytes):
        self.b = b
        self.i = 0

    def ws(self):
        while self.i < len(self.b) and self.b[self.i] in b" \t\n\r":
            self.i += 1

    def peek(self):
        return self.b[self.i] if self.i < len(self.b) else -1

    def value(self, depth: int) -> bool:
        c = self.peek()
        if c == 0x7B or c == 0x5B:
            if depth + 1 > JSON_DEPTH:
                return False
            close = 0x7D if c == 0x7B else 0x5D
            self.i += 1
            self.ws()
            if self.peek() == close:
                self.i += 1
                return True
            while True:
                if c == 0x7B:
                    if self.peek() != 0x22 or not self.string():
                        return False
                    self.ws()
                    if self.peek() != 0x3A:
                        return False
                    self.i += 1
                    self.ws()
                if not self.value(depth + 1):
                    return False
                self.ws()
                p = self.peek()
                if p == close:
                    self.i += 1
                    return True
                if p != 0x2C:
                    return False
                self.i += 1
                self.ws()
        if c == 0x22:
            return self.string()
        if c == 0x2D or 0x30 <= c <= 0x39:
            return self.number()
        for lit in (b"true", b"false", b"null"):
            if self.b.startswith(lit, self.i):
                self.i += len(lit)
                return True
        return False

    def string(self) -> bool:
        self.i += 1
        b = self.b
        while True:
            if self.i >= len(b):
                return False
            c = b[self.i]
            if c == 0x22:
                self.i += 1
                return True
            if c < 0x20:
                return False
            if c == 0x5C:
                self.i += 1
                if self.i >= len(b):
                    return False
                e = b[self.i]
                if e in b'"\\/bfnrt':
                    self.i += 1
                elif e == 0x75:
                    h = b[self.i + 1:self.i + 5]
                    if len(h) != 4 or any(x not in b"0123456789abcdefABCDEF" for x in h):
                        return False
                    self.i += 5
                else:
                    return False
                continue
            n = _utf8_len(b, self.i)
            if n == 0:
                return False
            self.i += n

    def number(self) -> bool:
        b = self.b
        if self.peek() == 0x2D:
            self.i += 1
        c = self.peek()
        if c == 0x30:
            self.i += 1
        elif 0x31 <= c <= 0x39:
            while 0x30 <= self.peek() <= 0x39:
                self.i += 1
        else:
            return False
        if self.peek() == 0x2E:
            self.i += 1
            if not 0x30 <= self.peek() <= 0x39:
                return False
            while 0x30 <= self.peek() <= 0x39:
                self.i += 1
        if self.peek() in (0x65, 0x45):
            self.i += 1
            if self.peek() in (0x2B, 0x2D):
                self.i += 1
            if not 0x30 <= self.peek() <= 0x39:
                return False
            while 0x30 <= self.peek() <= 0x39:
                self.i += 1
        return True


def json_oracle(b: bytes) -> str:
    j = _J(b)
    j.ws()
    if not j.value(0):
        return "err"
    j.ws()
    return "ok" if j.i == len(b) else "err"


def json_cases(rng: random.Random, n_random: int) -> list[bytes]:
    base = [b"", b" ", b"0", b"-0", b"01", b"-", b"1.", b".5", b"1e", b"1E+2", b"1e-0", b"-1.5e+10", b"0.0e0",
            b"true", b"tru", b"nulls", b"[]", b"{}", b"[,]", b"[1,]", b"{\"a\":1,}", b"{\"a\" : [ 1 , 2 ] }",
            b"{a:1}", b"{\"a\"}", b'"\\u12"', b'"\\u12g4"', b'"\\uD800"', b'"\\ud83d\\ude00"', b'"\\x"', b'"\\/"',
            b'"\t"', b'"\x7f"', b'"\x1f"', b'"\xc3\xa9"', b'"\xc3"', b'"\xc0\x80"', b'"\xed\xa0\x80"',
            b'"\xf4\x90\x80\x80"', b'"\xef\xbb\xbf"', b"\xef\xbb\xbf{}", b"\xa0", b"[1]x", b"[1] ", b"\x0b1",
            b"\x0c1", b"1 2", b"\"a\" \"b\"", b"[" * 64 + b"]" * 64, b"[" * 65 + b"]" * 65,
            b"{\"a\":" * 63 + b"1" + b"}" * 63, b"{\"a\":" * 64 + b"{}" + b"}" * 64, b"[" * 64, b"\"\\",
            b"-01", b"1.0e", b"1e+", b"2.", b"+1", b"Infinity", b"NaN", b"[1,2,3]", b"[\"\\\"\"]", b"\"\\u0000\""]
    cases = list(base)
    pieces = [b"1", b"-2.5e3", b"\"s\"", b"true", b"null", b"\"\\u00e9\"", b"\"\xe2\x82\xac\"", b"0"]

    def gen(depth: int) -> bytes:
        k = rng.randrange(6 if depth < 12 else 3)
        if k < 3:
            return rng.choice(pieces)
        if k < 5:
            return b"[" + b",".join(gen(depth + 1) for _ in range(rng.randrange(0, 4))) + b"]"
        return b"{" + b",".join(b"\"k%d\":" % i + gen(depth + 1) for i in range(rng.randrange(0, 4))) + b"}"

    for _ in range(n_random):
        d = bytearray(gen(0))
        m = rng.randrange(6)
        if m == 1 and d:
            del d[rng.randrange(len(d)):]
        elif m == 2 and d:
            d[rng.randrange(len(d))] = rng.choice(b",:[]{}\"\\ \x00\x80\xff0e.-")
        elif m == 3:
            d[rng.randrange(len(d) + 1):0] = rng.choice([b" ", b"\t", b"\r\n", b"\x0b"])
        elif m == 4:
            n = rng.randrange(60, 70)
            d = bytearray(b"[" * n + bytes(d) + b"]" * n)
        cases.append(bytes(d))
    return cases


def json_line(b: bytes) -> tuple[str, str]:
    return hx(b), json_oracle(b)


# --------------------------------------------------------------------------
# s7_c_literal: the value and C11 type of an integer constant
# --------------------------------------------------------------------------

C_TYPES = [("int", 31, True), ("unsigned int", 32, False), ("long", 63, True), ("unsigned long", 64, False),
           ("long long", 63, True), ("unsigned long long", 64, False)]


def c_literal_oracle(s: bytes) -> str:
    try:
        t = s.decode("ascii")
    except UnicodeDecodeError:
        return "err"
    i = 0
    if t[:2] in ("0x", "0X"):
        digits, base, i = "0123456789abcdefABCDEF", 16, 2
    elif t[:1] == "0":
        digits, base, i = "01234567", 8, 1
    else:
        digits, base = "0123456789", 10
        if not t[:1] or t[:1] not in "123456789":
            return "err"
    j = i
    while j < len(t) and t[j] in digits:
        j += 1
    body = t[i:j]
    if base == 16 and not body:
        return "err"
    if base == 8:
        body = "0" + body
    suffix = t[j:]
    usuf = {"": "", "u": "u", "U": "u"}
    lsuf = {"": "", "l": "l", "L": "l", "ll": "ll", "LL": "ll"}
    combo = None
    for u in ("", "u", "U"):
        for l in ("", "l", "L", "ll", "LL"):
            for order in ((u, l), (l, u)):
                if "".join(order) == suffix:
                    combo = (usuf[u], lsuf[l])
    if combo is None:
        return "err"
    v = int(body, base)
    u, l = combo
    dec = base == 10
    if not u and not l:
        cand = ["int", "long", "long long"] if dec else [c[0] for c in C_TYPES]
    elif u and not l:
        cand = ["unsigned int", "unsigned long", "unsigned long long"]
    elif l == "l" and not u:
        cand = ["long", "long long"] if dec else ["long", "unsigned long", "long long", "unsigned long long"]
    elif l == "l" and u:
        cand = ["unsigned long", "unsigned long long"]
    elif l == "ll" and not u:
        cand = ["long long"] if dec else ["long long", "unsigned long long"]
    else:
        cand = ["unsigned long long"]
    bits = {name: b for name, b, _ in C_TYPES}
    for name in cand:
        if v < (1 << bits[name]):
            return f"{v} {name.replace(' ', '_')}"
    return "err"


def c_literal_cases(rng: random.Random, n_random: int) -> list[bytes]:
    edges = ["0", "00", "08", "07", "0x", "0X0", "0xg", "1", "2147483647", "2147483648", "4294967295", "4294967296",
             "9223372036854775807", "9223372036854775808", "18446744073709551615", "18446744073709551616",
             "0x7fffffff", "0x80000000", "0xffffffff", "0x100000000", "0x7fffffffffffffff", "0x8000000000000000",
             "0xffffffffffffffff", "0x10000000000000000", "017777777777", "020000000000", "037777777777",
             "0777777777777777777777", "01777777777777777777777", "02000000000000000000000"]
    sufs = ["", "u", "U", "l", "L", "ul", "lu", "UL", "LU", "uL", "Lu", "ll", "LL", "ull", "llu", "ULL", "LLU",
            "uLL", "LLu", "lL", "Ll", "uu", "lll", "z", " ", "LUL"]
    cases = [(e + s).encode() for e in edges for s in sufs]
    cases += [b"", b" 1", b"1 ", b"-1", b"+1", b"1'000", b"0b101", b"1.0", b"1e3", b"0x1p3", b"\xff", b"0u", b"0xu"]
    for _ in range(n_random):
        base = rng.randrange(3)
        bits = rng.choice([8, 31, 32, 33, 63, 64, 65, rng.randrange(1, 70)])
        v = rng.randrange(0, 1 << bits) if rng.randrange(3) else (1 << bits) + rng.randrange(-2, 3)
        v = max(v, 0)
        body = str(v) if base == 0 else ("0" + format(v, "o")) if base == 1 else (rng.choice(["0x", "0X"]) + format(v, rng.choice(["x", "X"])))
        if base == 0 and body.startswith("0") and body != "0":
            body = body.lstrip("0") or "0"
        cases.append((body + rng.choice(sufs[:20] + ["", "", "u", "l"])).encode())
    return cases


def c_literal_line(b: bytes) -> tuple[str, str]:
    return hx(b), c_literal_oracle(b)


TASKS["s6_json"] = (json_cases, json_line)
TASKS["s7_c_literal"] = (c_literal_cases, c_literal_line)


# --------------------------------------------------------------------------
# s8_vm: a checked stack machine
# --------------------------------------------------------------------------

VM_ERR = {"ok": 0, "underflow": 1, "overflow": 2, "arith": 3, "divzero": 4, "opcode": 5, "truncated": 6,
          "jump": 7, "register": 8, "calldepth": 9, "ret": 10, "steps": 11}


def vm_oracle(prog: bytes) -> str:
    st: list[int] = []
    regs = [0] * 16
    calls: list[int] = []
    pc = 0
    steps = 0
    n = len(prog)

    def err(e: str) -> str:
        return f"err {VM_ERR[e]}"

    def fits(v: int) -> bool:
        return I64_MIN <= v <= I64_MAX

    while True:
        if pc == n:
            break
        if steps == 100000:
            return err("steps")
        steps += 1
        op = prog[pc]
        imm_len = {0x01: 1, 0x02: 8, 0x30: 1, 0x31: 1, 0x40: 1, 0x41: 1, 0x50: 2}.get(op, 0)
        if op not in (0x01, 0x02, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x20, 0x21, 0x22, 0x23, 0x30, 0x31, 0x40,
                      0x41, 0x50, 0x51, 0xFF):
            return err("opcode")
        if pc + 1 + imm_len > n:
            return err("truncated")
        imm = prog[pc + 1:pc + 1 + imm_len]
        nxt = pc + 1 + imm_len
        pops = {0x10: 2, 0x11: 2, 0x12: 2, 0x13: 2, 0x14: 2, 0x15: 1, 0x20: 1, 0x21: 2, 0x22: 1, 0x23: 2, 0x31: 1,
                0x41: 1}.get(op, 0)
        if len(st) < pops:
            return err("underflow")
        if op == 0x01:
            v = imm[0] - 256 if imm[0] >= 128 else imm[0]
            if len(st) == 256:
                return err("overflow")
            st.append(v)
        elif op == 0x02:
            v = int.from_bytes(imm, "little", signed=True)
            if len(st) == 256:
                return err("overflow")
            st.append(v)
        elif op in (0x10, 0x11, 0x12, 0x13, 0x14):
            b = st.pop()
            a = st.pop()
            if op in (0x13, 0x14) and b == 0:
                return err("divzero")
            if op == 0x10:
                r = a + b
            elif op == 0x11:
                r = a - b
            elif op == 0x12:
                r = a * b
            else:
                q = abs(a) // abs(b)
                q = q if (a < 0) == (b < 0) else -q
                r = q if op == 0x13 else a - b * q
            if not fits(r):
                return err("arith")
            st.append(r)
        elif op == 0x15:
            r = -st.pop()
            if not fits(r):
                return err("arith")
            st.append(r)
        elif op == 0x20:
            if len(st) == 256:
                return err("overflow")
            st.append(st[-1])
        elif op == 0x21:
            st[-1], st[-2] = st[-2], st[-1]
        elif op == 0x22:
            st.pop()
        elif op == 0x23:
            if len(st) == 256:
                return err("overflow")
            st.append(st[-2])
        elif op in (0x30, 0x31):
            off = imm[0] - 256 if imm[0] >= 128 else imm[0]
            take = True
            if op == 0x31:
                take = st.pop() == 0
            if take:
                t = nxt + off
                if not 0 <= t <= n:
                    return err("jump")
                nxt = t
        elif op in (0x40, 0x41):
            k = imm[0]
            if k >= 16:
                return err("register")
            if op == 0x40:
                if len(st) == 256:
                    return err("overflow")
                st.append(regs[k])
            else:
                regs[k] = st.pop()
        elif op == 0x50:
            off = int.from_bytes(imm, "little", signed=True)
            t = nxt + off
            if not 0 <= t <= n:
                return err("jump")
            if len(calls) == 32:
                return err("calldepth")
            calls.append(nxt)
            nxt = t
        elif op == 0x51:
            if not calls:
                return err("ret")
            nxt = calls.pop()
        elif op == 0xFF:
            break
        pc = nxt
    return "ok " + (str(st[-1]) if st else "-")


def vm_cases(rng: random.Random, n_random: int) -> list[bytes]:
    p64 = lambda v: bytes([0x02]) + (v & ((1 << 64) - 1)).to_bytes(8, "little")
    cases = [
        b"", b"\xff", b"\x01\x05", b"\x01", b"\x02\x01\x02", b"\x10", b"\x01\x01\x10", b"\x01\x02\x01\x03\x10",
        p64(I64_MAX) + b"\x01\x01\x10", p64(I64_MIN) + b"\x01\xff\x13", p64(I64_MIN) + b"\x01\xff\x14",
        p64(I64_MIN) + b"\x15", b"\x01\x07\x01\x00\x13", b"\x01\xf9\x01\x02\x13", b"\x01\xf9\x01\x02\x14",
        b"\x01\x07\x01\xfe\x14", b"\x30\x00", b"\x30\xfe", b"\x30\x7f", b"\x30\x01\xff\x01\x09",
        b"\x01\x00\x31\x02\x01\x05\x01\x06", b"\x01\x01\x31\x02\x01\x05\x01\x06", b"\x40\x10", b"\x41\x0f",
        b"\x01\x05\x41\x0f\x40\x0f", b"\x50\x00\x00", b"\x51", b"\x50\x01\x00\xff\x51", b"\x50\xfd\xff",
        b"\x30\xfe" + b"\x00", b"\x01\x01" * 257, b"\x01\x01" * 256, b"\x20", b"\x01\x01\x20\x20\x21\x22\x23",
        b"\x07", b"\x50\x05\x00", b"\x50\x03\x00", b"\x02\x01\x02\x03\x04\x05\x06\x07",
        p64(3037000500) + b"\x20\x12", p64(-3037000500) + p64(3037000499) + b"\x12",
        b"\x01\x05\x30\xfc",  # loop forever: steps
    ]
    for _ in range(n_random):
        prog = bytearray()
        depth = 0
        pops = {0x10: 2, 0x11: 2, 0x12: 2, 0x13: 2, 0x14: 2, 0x15: 1, 0x20: 1, 0x21: 2, 0x22: 1, 0x23: 2, 0x31: 1,
                0x41: 1}
        for _ in range(rng.randrange(1, 30)):
            op = rng.choice([0x01, 0x01, 0x02, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x20, 0x21, 0x22, 0x23, 0x30, 0x31,
                             0x40, 0x41, 0x50, 0x51, 0xFF, rng.randrange(256)])
            while depth < pops.get(op, 0) and rng.randrange(10) < 9:
                prog += bytes([0x01, rng.choice([0, 1, 2, 7, 0xFF, 0x80, 0x7F, rng.randrange(256)])])
                depth += 1
            depth += {0x01: 1, 0x02: 1, 0x20: 1, 0x23: 1, 0x40: 1}.get(op, 0) - pops.get(op, 0) + (1 if op in (0x10, 0x11, 0x12, 0x13, 0x14, 0x15) else 0)
            depth = max(depth, 0)
            prog.append(op)
            if op == 0x01:
                prog.append(rng.randrange(256))
            elif op == 0x02:
                v = rng.choice([I64_MAX, I64_MIN, -1, 0, 1 << 62, rng.randrange(I64_MIN, I64_MAX)])
                prog += (v & ((1 << 64) - 1)).to_bytes(8, "little")
            elif op in (0x30, 0x31):
                prog.append(rng.choice([0, 1, 2, 3, 0xFE, 0xFC, 0xF0, rng.randrange(256)]))
            elif op in (0x40, 0x41):
                prog.append(rng.choice([0, 3, 15, 16, rng.randrange(256)]))
            elif op == 0x50:
                prog += rng.choice([0, 2, 5, -3, -6, rng.randrange(-40, 40)]).to_bytes(2, "little", signed=True)
        if rng.randrange(8) == 0 and prog:
            del prog[rng.randrange(len(prog)):]
        cases.append(bytes(prog))
    return cases


def vm_line(b: bytes) -> tuple[str, str]:
    return hx(b), vm_oracle(b)


TASKS["s8_vm"] = (vm_cases, vm_line)
