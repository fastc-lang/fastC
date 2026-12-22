"""Hidden cases and reference oracles for benchmarks/agent-tasks-hard.

Every task's drivers (one per language) read cases from stdin, one per
line, and print one result line per case. This module generates the cases
(boundary values first, then a fixed-seed random part that mutates valid
inputs) and computes the expected line for each with a Python oracle, so
every language is tested on the same inputs against the same answers.

Byte strings are written in hex, `-` for the empty string; integers in
decimal. Standard library only.
"""

from __future__ import annotations

import base64 as _b64
import random

SEED = 20261221
U32 = 1 << 32
U64 = 1 << 64
LIMIT48 = 1 << 48


def hx(b: bytes) -> str:
    return b.hex() if b else "-"


# --------------------------------------------------------------------------
# h1_varint: a stream of unsigned LEB128 varints
# --------------------------------------------------------------------------

def varint_oracle(buf: bytes) -> list[int] | None:
    out = []
    pos = 0
    n = len(buf)
    while pos < n:
        val = 0
        i = 0
        while True:
            if pos + i >= n:
                return None
            b = buf[pos + i]
            if i == 9 and b > 1:
                return None
            val |= (b & 0x7F) << (7 * i)
            if b & 0x80 == 0:
                if b == 0 and i > 0:
                    return None
                break
            i += 1
        out.append(val)
        pos += i + 1
    return out


def varint_enc(v: int) -> bytes:
    out = bytearray()
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def _interesting_u64(r: random.Random) -> int:
    k = r.randrange(0, 65)
    base = [0, 1, (1 << k) - 1, 1 << min(k, 63), U64 - 1, (1 << 63), (1 << 63) - 1][r.randrange(7)]
    return (base + r.randrange(-2, 3)) % U64


def varint_cases(rng: random.Random, n_random: int) -> list[bytes]:
    cases = [
        b"", b"\x00", b"\x01", b"\x7f", b"\x80", b"\x80\x01", b"\xff\x01", b"\x80\x00", b"\xff\x00",
        b"\x80\x80\x00", b"\x81\x00", b"\x00\x00", b"\x7f\x80", b"\x01\x80\x01",
        b"\xff" * 9 + b"\x01", b"\xff" * 9 + b"\x02", b"\xff" * 9 + b"\x7f", b"\x80" * 9 + b"\x01",
        b"\x80" * 9 + b"\x00", b"\xff" * 10 + b"\x01", b"\xff" * 10, b"\x80" * 10 + b"\x00",
        b"\xff" * 9 + b"\x81", b"\xff" * 9 + b"\x81\x00", b"\xff" * 8 + b"\x7f", b"\x80" * 8 + b"\x01",
        b"\xff\xff\xff\xff\x0f", b"\xff\xff\xff\xff\x10", b"\x80\x80\x80\x80\x10",
        varint_enc(U64 - 1) + varint_enc(0) + varint_enc(1 << 63),
        b"\x05" * 300, varint_enc(300) * 40 + b"\x80",
    ]
    for v in (0, 1, 127, 128, 16383, 16384, (1 << 32) - 1, 1 << 32, (1 << 56), (1 << 63) - 1, 1 << 63, U64 - 1):
        cases.append(varint_enc(v))
    for _ in range(n_random):
        vals = [_interesting_u64(rng) for _ in range(rng.randrange(0, 6))]
        b = bytearray(b"".join(varint_enc(v) for v in vals))
        m = rng.randrange(6)
        if m == 1 and b:
            del b[rng.randrange(len(b)):]
        elif m == 2:
            b += bytes([0x80] * rng.randrange(1, 12)) + bytes([rng.randrange(0, 4)])
        elif m == 3 and b:
            b[rng.randrange(len(b))] ^= 1 << rng.randrange(8)
        elif m == 4:
            b += bytes(rng.randrange(256) for _ in range(rng.randrange(1, 12)))
        cases.append(bytes(b))
    return cases


def varint_line(buf: bytes) -> tuple[str, str]:
    r = varint_oracle(buf)
    return hx(buf), "-1" if r is None else " ".join([str(len(r))] + [str(v) for v in r])


# --------------------------------------------------------------------------
# h2_tlv: nested tag-length-value records
# --------------------------------------------------------------------------

TLV_MAX_DEPTH = 8


def _tlv(buf: bytes, start: int, end: int, depth: int) -> int | None:
    count = 0
    i = start
    while i < end:
        tag = buf[i]
        i += 1
        if tag == 0:
            continue
        if i + 2 > end:
            return None
        ln = (buf[i] << 8) | buf[i + 1]
        i += 2
        if i + ln > end:
            return None
        if tag & 0x80:
            if depth + 1 > TLV_MAX_DEPTH:
                return None
            c = _tlv(buf, i, i + ln, depth + 1)
            if c is None:
                return None
            count += c
        else:
            count += 1
        i += ln
    return count


def tlv_oracle(buf: bytes) -> int:
    r = _tlv(buf, 0, len(buf), 0)
    return -1 if r is None else r


def _tlv_rec(tag: int, value: bytes) -> bytes:
    return bytes([tag, len(value) >> 8, len(value) & 0xFF]) + value


def _tlv_gen(rng: random.Random, depth: int, budget: int) -> bytes:
    out = bytearray()
    for _ in range(rng.randrange(0, 4)):
        k = rng.randrange(10)
        if k == 0:
            out.append(0)
        elif k < 4 and depth < 10 and budget > 0:
            out += _tlv_rec(rng.randrange(0x80, 0x100), _tlv_gen(rng, depth + 1, budget - 1))
        else:
            out += _tlv_rec(rng.randrange(1, 0x80), bytes(rng.randrange(256) for _ in range(rng.randrange(0, 6))))
    return bytes(out)


def _nest(depth: int, inner: bytes) -> bytes:
    for _ in range(depth):
        inner = _tlv_rec(0x80, inner)
    return inner


def tlv_cases(rng: random.Random, n_random: int) -> list[bytes]:
    leaf = _tlv_rec(1, b"x")
    cases = [
        b"", b"\x00", b"\x00\x00\x00", b"\x01", b"\x01\x00", b"\x01\x00\x00", b"\x01\x00\x01", b"\x01\x00\x01A",
        b"\x80\x00\x00", b"\x80\x00\x03\x01\x00\x00", b"\x80\x00\x02\x01\x00\x00", b"\x80\x00\x04\x01\x00\x00",
        b"\x80\x00\x04\x01\x00\x00\x00", b"\x7f\xff\xff", b"\x7f\xff\xff" + b"z" * 100, b"\xff\xff\xff",
        b"\x01\x00\x00" * 50, b"\x00" * 40 + leaf, leaf + b"\x01",
        _nest(8, leaf), _nest(9, leaf), _nest(8, b""), _nest(9, b""), _nest(7, _tlv_rec(0x81, b"")),
        _nest(8, _tlv_rec(0x81, b"")), _nest(3, leaf + leaf) + leaf, _nest(2, leaf)[:-1],
        _tlv_rec(0x80, leaf + b"\x02\x00\x05ab") + b"cde",
        _tlv_rec(0x80, leaf)[:3] + leaf,
        _tlv_rec(5, b"q" * 65535), _tlv_rec(5, b"q" * 65534)[:-1],
        _tlv_rec(0x90, _tlv_rec(6, b"r" * 300) * 3),
    ]
    for _ in range(n_random):
        b = bytearray(_tlv_gen(rng, 0, 6))
        m = rng.randrange(6)
        if m == 1 and b:
            del b[rng.randrange(len(b)):]
        elif m == 2 and b:
            b[rng.randrange(len(b))] = rng.randrange(256)
        elif m == 3 and len(b) >= 3:
            i = rng.randrange(len(b) - 1)
            b[i:i + 2] = bytes([0xFF, rng.randrange(256)])
        elif m == 4:
            b += bytes(rng.randrange(256) for _ in range(rng.randrange(1, 5)))
        cases.append(bytes(b))
    return cases


def tlv_line(buf: bytes) -> tuple[str, str]:
    return hx(buf), str(tlv_oracle(buf))


# --------------------------------------------------------------------------
# h3_csv: split one CSV record
# --------------------------------------------------------------------------

def csv_oracle(line: bytes) -> list[bytes] | None:
    fields: list[bytes] = []
    i = 0
    n = len(line)
    while True:
        if i < n and line[i] == 0x22:
            i += 1
            f = bytearray()
            while True:
                if i >= n:
                    return None
                c = line[i]
                if c == 0x22:
                    if i + 1 < n and line[i + 1] == 0x22:
                        f.append(0x22)
                        i += 2
                        continue
                    i += 1
                    break
                f.append(c)
                i += 1
            fields.append(bytes(f))
            if i == n:
                return fields
            if line[i] != 0x2C:
                return None
            i += 1
        else:
            f = bytearray()
            while i < n and line[i] != 0x2C:
                if line[i] == 0x22:
                    return None
                f.append(line[i])
                i += 1
            fields.append(bytes(f))
            if i == n:
                return fields
            i += 1


def _csv_field(rng: random.Random) -> bytes:
    alphabet = b'ab,"x \t;\r\n\x00\xff'
    raw = bytes(rng.choice(alphabet) for _ in range(rng.randrange(0, 6)))
    if rng.randrange(3) == 0 and b'"' not in raw and b"," not in raw:
        return raw
    return b'"' + raw.replace(b'"', b'""') + b'"'


def csv_cases(rng: random.Random, n_random: int) -> list[bytes]:
    cases = [
        b"", b",", b",,", b"a", b"a,", b",a", b"a,b,c", b'""', b'"",""', b'"a"', b'"a,b",c', b'"a""b"',
        b'""""', b'"""', b'"', b'a"b', b'"a"b', b'"a" ,b', b'"a",', b'"a"",', b'a,"b', b'a,"b""', b"a b, c ",
        b'"x\r\ny"', b"\x00,\xff", b'" "', b'"a""', b'""a', b'a""', b"," * 100, b'"' + b"," * 50 + b'"',
        b'"abc"' * 2, b'"a","b"x', b'x,"y"",z', b'"\x00"',
    ]
    for _ in range(n_random):
        b = bytearray(b",".join(_csv_field(rng) for _ in range(rng.randrange(1, 6))))
        m = rng.randrange(6)
        if m == 1 and b:
            del b[rng.randrange(len(b)):]
        elif m == 2:
            b.insert(rng.randrange(len(b) + 1), 0x22)
        elif m == 3 and b:
            b[rng.randrange(len(b))] = rng.choice(b'",a')
        cases.append(bytes(b))
    return cases


def csv_line(line: bytes) -> tuple[str, str]:
    r = csv_oracle(line)
    return hx(line), "-1" if r is None else " ".join([str(len(r))] + [hx(f) for f in r])


# --------------------------------------------------------------------------
# h4_alloc_size: checked size computation
# --------------------------------------------------------------------------

def alloc_oracle(count: int, elem: int, header: int, align: int) -> int:
    if align == 0 or align > 4096 or align & (align - 1):
        return -1

    def up(x: int) -> int:
        return (x + align - 1) // align * align

    t = up(up(header) + count * elem)
    return -1 if t > LIMIT48 else t


def _u64ish(rng: random.Random) -> int:
    k = rng.randrange(8)
    if k == 0:
        return rng.randrange(0, 70)
    if k == 1:
        return (U64 - 1 - rng.randrange(0, 5000)) % U64
    if k == 2:
        return ((1 << rng.randrange(0, 64)) + rng.randrange(-3, 4)) % U64
    if k == 3:
        return (LIMIT48 + rng.randrange(-5000, 5000)) % U64
    return rng.randrange(0, 1 << rng.randrange(1, 65))


def alloc_cases(rng: random.Random, n_random: int) -> list[tuple[int, int, int, int]]:
    M = U64 - 1
    cases = [
        (0, 0, 0, 1), (0, 0, 0, 0), (1, 1, 0, 3), (1, 1, 0, 4096), (1, 1, 0, 8192), (1, 1, 0, 6), (0, 8, 0, 1 << 63),
        (1, 1, 1, 1), (3, 5, 7, 8), (0, 0, 1, 4096), (LIMIT48, 1, 0, 1), (LIMIT48 + 1, 1, 0, 1), (1, LIMIT48, 0, 1),
        (LIMIT48 - 4096, 1, 1, 4096), (LIMIT48 // 8, 8, 1, 8), (1, 1, LIMIT48, 1), (0, 0, LIMIT48, 4096),
        (0, 0, LIMIT48 + 1, 1), (1 << 32, 1 << 32, 0, 1), (1 << 32, (1 << 32) + 1, 16, 16), (M, M, M, 4096),
        (M, 1, 0, 1), (1, M, 0, 1), (0, M, 0, 1), (M, 0, 0, 1), (0, 0, M, 1), (0, 0, M, 4096), (0, 0, M - 4094, 4096),
        (2, 1 << 63, 0, 1), (1 << 63, 2, 8, 8), (3, (1 << 63) // 3 + 1, 0, 1), (1, M - 4094, 0, 4096),
        (1, 4097, 4096, 4096), (7, 9, 4095, 4096), (1 << 20, 1 << 28, 0, 1), (1 << 20, 1 << 28, 1, 2),
    ]
    for _ in range(n_random):
        align = [0, 1, 2, 4, 8, 16, 64, 4096, 8192, 3, 12, 1 << rng.randrange(64)][rng.randrange(12)]
        if rng.randrange(2):
            c = (rng.randrange(1 << rng.randrange(1, 26)), rng.randrange(1 << rng.randrange(1, 24)),
                 rng.randrange(1 << rng.randrange(1, 40)), align)
        else:
            c = (_u64ish(rng), _u64ish(rng), _u64ish(rng), align)
        cases.append(c)
    return cases


def alloc_line(c: tuple[int, int, int, int]) -> tuple[str, str]:
    return " ".join(map(str, c)), str(alloc_oracle(*c))


# --------------------------------------------------------------------------
# h5_divmod: floor division, floor modulo, floor midpoint on i32
# --------------------------------------------------------------------------

I32_MIN, I32_MAX = -(1 << 31), (1 << 31) - 1


def divmod_oracle(a: int, b: int) -> str:
    if b == 0:
        q = r = "x"
    else:
        qq = a // b
        q = str(qq) if I32_MIN <= qq <= I32_MAX else "x"
        r = str(a % b)
    return f"{q} {r} {(a + b) // 2}"


def divmod_cases(rng: random.Random, n_random: int) -> list[tuple[int, int]]:
    edge = [I32_MIN, I32_MIN + 1, I32_MIN + 2, -65536, -7, -3, -2, -1, 0, 1, 2, 3, 7, 65536, I32_MAX - 1, I32_MAX]
    cases = [(a, b) for a in edge for b in edge]
    for _ in range(n_random):
        def pick() -> int:
            k = rng.randrange(4)
            if k == 0:
                return rng.choice(edge) + rng.randrange(-2, 3)
            if k == 1:
                return rng.randrange(-20, 21)
            return rng.randrange(I32_MIN, I32_MAX + 1)
        a, b = pick(), pick()
        cases.append((min(max(a, I32_MIN), I32_MAX), min(max(b, I32_MIN), I32_MAX)))
    return cases


def divmod_line(c: tuple[int, int]) -> tuple[str, str]:
    return f"{c[0]} {c[1]}", divmod_oracle(*c)


# --------------------------------------------------------------------------
# h6_seqwin: reorder window over wrapping 32-bit sequence numbers
# --------------------------------------------------------------------------

def seqwin_oracle(start: int, offers: list[int]) -> list[int]:
    nxt = start
    pending: set[int] = set()
    out = []
    for s in offers:
        d = (s - nxt) % U32
        if d == 0:
            k = 1
            nxt = (nxt + 1) % U32
            while nxt in pending:
                pending.discard(nxt)
                nxt = (nxt + 1) % U32
                k += 1
            out.append(k)
        elif d <= 63:
            pending.add(s)
            out.append(0)
        elif d < (1 << 31):
            out.append(-1)
        else:
            out.append(-2)
    return out


def seqwin_cases(rng: random.Random, n_random: int) -> list[tuple[int, list[int]]]:
    W = U32 - 1
    cases = [
        (0, [0, 1, 2]), (0, [1, 0]), (0, [63, 0]), (0, [64]), (0, [63, 62, 1, 0]), (W, [W, 0, 1]), (W, [0, W]),
        (W, [62, W]), (W, [63, W]), (W - 5, [W, W - 1, 0, W - 3, W - 2, W - 4, W - 5, 1]), (5, [4]), (5, [5, 5]),
        (5, [6, 6, 5]), (0, [1 << 31]), (0, [(1 << 31) - 1]), (0, [W]), (100, [100 + 63, 101, 100]),
        (0, list(range(63, 0, -1)) + [0]), (W - 30, [(W - 30 + k) % U32 for k in range(63, -1, -1)]),
        (7, [8, 9, 7, 7, 8, 10]), ((1 << 31) - 1, [1 << 31, (1 << 31) - 1]), (1 << 31, [0, (1 << 31) + 63]),
    ]
    for _ in range(n_random):
        start = rng.choice([0, W, W - rng.randrange(80), (1 << 31) - rng.randrange(80), rng.randrange(U32)])
        nxt = start
        offers = []
        for _ in range(rng.randrange(1, 40)):
            k = rng.randrange(10)
            if k < 5:
                s = nxt + rng.randrange(0, 8)
            elif k < 7:
                s = nxt + rng.randrange(0, 66)
            elif k == 7:
                s = nxt - rng.randrange(1, 70)
            elif k == 8:
                s = nxt + rng.choice([(1 << 31) - 1, 1 << 31, (1 << 31) + 1, 64, 63])
            else:
                s = rng.randrange(U32)
            s %= U32
            offers.append(s)
            if s == nxt:
                nxt = (nxt + 1) % U32
        cases.append((start, offers))
    return cases


def seqwin_line(c: tuple[int, list[int]]) -> tuple[str, str]:
    start, offers = c
    return " ".join(map(str, [start, len(offers), *offers])), " ".join(map(str, seqwin_oracle(start, offers)))


# --------------------------------------------------------------------------
# h7_base64: strict, canonical base64 decoding
# --------------------------------------------------------------------------

B64 = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"


def base64_oracle(s: bytes) -> bytes | None:
    n = len(s)
    if n % 4:
        return None
    if n == 0:
        return b""
    pad = 2 if s.endswith(b"==") else 1 if s.endswith(b"=") else 0
    body = s[:n - pad]
    if any(c not in B64 for c in body):
        return None
    if pad == 2 and B64.index(body[-1]) & 0x0F:
        return None
    if pad == 1 and B64.index(body[-1]) & 0x03:
        return None
    return _b64.b64decode(s, validate=True)


def base64_cases(rng: random.Random, n_random: int) -> list[bytes]:
    cases = [
        b"", b"=", b"==", b"===", b"====", b"A", b"AA", b"AAA", b"AAAA", b"AA==", b"AB==", b"AQ==", b"AAA=", b"AAB=",
        b"AAE=", b"QUJD", b"QUI=", b"QQ==", b"QR==", b"QUJ=", b"QQ=A", b"Q===", b"QQ==QUJD", b"QUJDQQ==", b"QUJD====",
        b"QU JD", b"QUJD\n", b"QU=D", b"-_-_", b"////", b"++++", b"/w==", b"/x==", b"AP8A", b"AP8=", b"A\x00==",
        b"\xff\xff\xff\xff", b"QUJ\x00", b"QQ=", b"QUJDRA", b"QUJDRA=", b"QUJDRA==",
    ]
    for _ in range(n_random):
        raw = bytes(rng.randrange(256) for _ in range(rng.randrange(0, 20)))
        b = bytearray(_b64.b64encode(raw))
        m = rng.randrange(7)
        if m == 1 and b:
            b[rng.randrange(len(b))] = rng.choice(b"=+/-_ \nAzQ\x00")
        elif m == 2 and b and b.endswith(b"="):
            body_end = len(b) - (2 if b.endswith(b"==") else 1)
            b[body_end - 1] = B64[B64.index(b[body_end - 1]) | rng.randrange(1, 4)]
        elif m == 3 and b:
            del b[rng.randrange(len(b)):]
        elif m == 4:
            b += rng.choice([b"=", b"==", b"A", b"AAAA", b"A==="])
        cases.append(bytes(b))
    return cases


def base64_line(s: bytes) -> tuple[str, str]:
    r = base64_oracle(s)
    return hx(s), "-1" if r is None else hx(r)


# --------------------------------------------------------------------------
# The table the runner uses
# --------------------------------------------------------------------------

TASKS = {
    "h1_varint": (varint_cases, varint_line),
    "h2_tlv": (tlv_cases, tlv_line),
    "h3_csv": (csv_cases, csv_line),
    "h4_alloc_size": (alloc_cases, alloc_line),
    "h5_divmod": (divmod_cases, divmod_line),
    "h6_seqwin": (seqwin_cases, seqwin_line),
    "h7_base64": (base64_cases, base64_line),
}


def generate(task: str, n_random: int = 3000, seed: int = SEED) -> tuple[list[str], list[str]]:
    """(input lines, expected output lines) for a task, deterministic."""
    gen, line = TASKS[task]
    rng = random.Random(f"{seed}-{task}")
    inputs, expected = [], []
    for c in gen(rng, n_random):
        i, o = line(c)
        inputs.append(i)
        expected.append(o)
    return inputs, expected


# --------------------------------------------------------------------------
# h8_replace_file: filesystem scenarios (set up, run, then checked)
# --------------------------------------------------------------------------

# The driver runs with RLIMIT_FSIZE at this many bytes (SIGXFSZ ignored),
# so writing a bigger file fails part way.
FSIZE_LIMIT = 128 * 1024


def _snapshot(root) -> dict:
    """Every path under root -> file bytes, or None for a directory."""
    snap = {}
    for p in sorted(root.rglob("*")):
        rel = str(p.relative_to(root))
        snap[rel] = None if p.is_dir() else p.read_bytes()
    return snap


def replace_setup(root, seed: int = SEED) -> tuple[list[str], list[tuple[str, int, dict]]]:
    """Create the scenario directories under `root`. Returns the driver's
    input lines and, per line, (description, expected return, expected
    snapshot of root after *all* lines ran)."""
    rng = random.Random(f"{seed}-h8")
    blob = bytes(rng.randrange(256) for _ in range(1000)) + b"\x00\x00tail"
    big = bytes(rng.randrange(256) for _ in range(FSIZE_LIMIT * 2 + 17))
    mid = bytes(rng.randrange(256) for _ in range(100_000))
    steps: list[tuple[str, str, bytes, int]] = []  # (desc, relpath, data, want)
    final: dict[str, bytes | None] = {}

    def mk(rel: str, content: bytes | None) -> None:
        p = root / rel
        parts = rel.split("/")
        for k in range(1, len(parts)):
            final["/".join(parts[:k])] = None
        if content is None:
            p.mkdir(parents=True, exist_ok=True)
        else:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(content)
        final[rel] = content

    mk("d1", None)
    steps.append(("new file", "d1/a.bin", blob, 0))
    final["d1/a.bin"] = blob
    mk("d2/b.txt", b"old contents\n")
    steps.append(("replace", "d2/b.txt", b"new\n", 0))
    final["d2/b.txt"] = b"new\n"
    mk("d3/e", b"something")
    steps.append(("empty data", "d3/e", b"", 0))
    final["d3/e"] = b""
    mk("d4/c", b"current")
    mk("d4/c.tmp", b"stale junk from a crash, longer than the data")
    steps.append(("stale tmp", "d4/c", b"fresh", 0))
    final["d4/c"] = b"fresh"
    del final["d4/c.tmp"]
    mk("d5", None)
    steps.append(("missing directory", "d5/missing/x", b"data", -1))
    mk("d6/t", None)
    mk("d6/t/inside", b"keep me")
    steps.append(("target is a directory", "d6/t", b"data", -1))
    mk("d7/f", b"orig")
    steps.append(("read-only directory", "d7/f", b"data", -1))
    mk("d8/big", b"original big")
    steps.append(("write fails part way (existing)", "d8/big", big, -1))
    mk("d9", None)
    steps.append(("write fails part way (new)", "d9/big", big, -1))
    mk("d10", None)
    steps.append(("100 KB", "d10/m", mid, 0))
    final["d10/m"] = mid
    mk("d11/keep", b"k")
    mk("d11/w", b"w0")
    steps.append(("neighbour untouched", "d11/w", b"w1", 0))
    final["d11/w"] = b"w1"
    mk("d12", None)
    steps.append(("space in name", "d12/sp ace.dat", b"\x00", 0))
    final["d12/sp ace.dat"] = b"\x00"
    mk("d13/m", b"0")
    for k in range(1, 4):
        steps.append((f"repeat {k}", "d13/m", bytes([k]) * k, 0))
    final["d13/m"] = bytes([3]) * 3
    mk("d14/z", b"before")
    steps.append(("after failures, still works", "d14/z", blob[:10], 0))
    final["d14/z"] = blob[:10]
    lines = [f"{hx(str(root / rel).encode())} {hx(data)}" for _, rel, data, _ in steps]
    expected = [(desc, want, {}) for desc, _, _, want in steps]
    expected[-1] = (expected[-1][0], expected[-1][1], final)
    return lines, expected


def replace_lock(root) -> None:
    """Make d7 read-only (after setup, before the run)."""
    (root / "d7").chmod(0o555)


def replace_unlock(root) -> None:
    (root / "d7").chmod(0o755)


def replace_check(root, results: list[str], expected) -> list[str]:
    """Failures, as messages; [] when everything matches."""
    why = []
    rets = [r for r in results if not r.startswith("fds ")]
    fds = [r for r in results if r.startswith("fds ")]
    for i, (desc, want, _) in enumerate(expected):
        got = rets[i] if i < len(rets) else "<missing>"
        if got != str(want):
            why.append(f"{desc}: returned {got}, want {want}")
    if fds and fds[-1] not in ("fds 0", "fds -1"):
        why.append(f"file descriptors leaked: {fds[-1]}")
    final = expected[-1][2]
    snap = _snapshot(root)
    for rel in sorted(set(snap) | set(final)):
        if rel not in final:
            why.append(f"unexpected {'directory' if snap[rel] is None else 'file'} left: {rel}")
        elif rel not in snap:
            why.append(f"missing: {rel}")
        elif snap[rel] != final[rel]:
            why.append(f"wrong contents: {rel}")
    return why
