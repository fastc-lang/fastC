"""Reference model of minikv (SPEC.md), the oracle for the hidden tests.

`run(data, version)` returns the exact bytes minikv must print for the
input bytes `data`. `version` is the interface version: 1 is the starting
interface, under which `main` cannot pass a negative INCR delta to the
codec (so `INCR k -N` is `ERR PARSE`); 2 is the interface after the
approved spec change, which implements SPEC.md in full. Standard library
only.
"""

from __future__ import annotations

SECRET = b"opensesame"
MAX_LINE = 256
MAX_KEY = 32
MAX_VAL = 64
CAPACITY = 64
BUCKET = 10
MS_PER_TOKEN = 200
U32_MAX = 4294967295

KEY_EXTRA = set(b"_.:-")
ARITY = {b"AUTH": 1, b"SET": 2, b"GET": 1, b"DEL": 1, b"INCR": 2, b"TICK": 1}
# argument kinds per verb
KINDS = {
    b"AUTH": ["token"],
    b"SET": ["key", "value"],
    b"GET": ["key"],
    b"DEL": ["key"],
    b"INCR": ["key", "delta"],
    b"TICK": ["number"],
}


def is_key_byte(b: int) -> bool:
    return (48 <= b <= 57) or (65 <= b <= 90) or (97 <= b <= 122) or b in KEY_EXTRA


def is_value_byte(b: int) -> bool:
    return 0x21 <= b <= 0x7E


def fnv1a(key: bytes) -> int:
    h = 2166136261
    for b in key:
        h = ((h ^ b) * 16777619) & 0xFFFFFFFF
    return h


def canonical(digits: bytes) -> int | None:
    """The value of a canonical number, or None."""
    if not (1 <= len(digits) <= 10) or not all(48 <= b <= 57 for b in digits):
        return None
    if len(digits) > 1 and digits[0] == 48:
        return None
    v = int(digits)
    return v if v <= U32_MAX else None


def split_lines(data: bytes) -> list[bytes]:
    parts = data.split(b"\n")
    if parts and parts[-1] == b"":
        parts.pop()
    return parts


def check_arg(kind: str, a: bytes) -> str | None:
    """None if the argument is fine, else 'PARSE' or 'TOOLONG'."""
    if kind == "key":
        if not all(is_key_byte(b) for b in a):
            return "PARSE"
        return "TOOLONG" if len(a) > MAX_KEY else None
    if kind in ("value", "token"):
        if not all(is_value_byte(b) for b in a):
            return "PARSE"
        return "TOOLONG" if len(a) > MAX_VAL else None
    if kind == "number":
        return None if (1 <= len(a) <= 10 and all(48 <= b <= 57 for b in a)) else "PARSE"
    if kind == "delta":
        d = a[1:] if a[:1] == b"-" else a
        return None if (1 <= len(d) <= 10 and all(48 <= b <= 57 for b in d)) else "PARSE"
    raise ValueError(kind)


def parse(line: bytes) -> tuple[str, list[bytes]] | str:
    """(verb, args) or an error name. `line` has its LF removed."""
    if line.endswith(b"\r"):
        line = line[:-1]
    if len(line) > MAX_LINE:
        return "TOOLONG"
    parts = line.split(b" ")
    if any(p == b"" for p in parts):
        return "PARSE"
    verb, args = parts[0], parts[1:]
    if verb not in ARITY or len(args) != ARITY[verb]:
        return "PARSE"
    for kind, a in zip(KINDS[verb], args):
        bad = check_arg(kind, a)
        if bad:
            return bad
    return verb.decode(), args


class Session:
    def __init__(self, version: int = 2):
        self.version = version
        self.locked = False
        self.authed = False
        self.failures = 0
        self.tokens = BUCKET
        self.carry = 0
        self.store: dict[bytes, bytes] = {}

    def refill(self, ms: int) -> None:
        total = self.carry + ms
        self.tokens = min(BUCKET, self.tokens + total // MS_PER_TOKEN)
        self.carry = total % MS_PER_TOKEN
        if self.tokens == BUCKET:
            self.carry = 0

    def handle(self, line: bytes) -> bytes:
        if self.locked:
            return b"ERR LOCKED"
        p = parse(line)
        if isinstance(p, str):
            return b"ERR " + p.encode()
        verb, args = p
        if verb == "TICK":
            ms = canonical(args[0])
            if ms is None:
                return b"ERR PARSE"
            self.refill(ms)
            return b"OK"
        if verb == "INCR":
            raw = args[1]
            neg = raw[:1] == b"-"
            mag = canonical(raw[1:] if neg else raw)
            if mag is None or (neg and self.version < 2):
                # Not canonical; or, before the spec change, main reads the
                # delta with the codec's unsigned reader, which rejects '-'.
                return b"ERR PARSE"
            delta = -mag if neg else mag
        if self.tokens == 0:
            return b"ERR LIMIT"
        self.tokens -= 1
        if verb == "AUTH":
            if args[0] == SECRET:
                self.authed = True
                self.failures = 0
                return b"OK"
            self.authed = False
            self.failures += 1
            if self.failures >= 3:
                self.locked = True
            return b"ERR AUTH"
        if not self.authed:
            return b"ERR NOAUTH"
        key = args[0]
        if verb == "SET":
            if key not in self.store and len(self.store) >= CAPACITY:
                return b"ERR FULL"
            self.store[key] = args[1]
            return b"OK"
        if verb == "GET":
            return b"VALUE " + self.store[key] if key in self.store else b"NOTFOUND"
        if verb == "DEL":
            if key in self.store:
                del self.store[key]
                return b"OK"
            return b"NOTFOUND"
        if verb == "INCR":
            cur = 0
            if key in self.store:
                c = canonical(self.store[key])
                if c is None:
                    return b"ERR TYPE"
                cur = c
            new = cur + delta
            if new < 0 or new > U32_MAX:
                return b"ERR RANGE"
            if key not in self.store and len(self.store) >= CAPACITY:
                return b"ERR FULL"
            self.store[key] = str(new).encode()
            return b"VALUE " + str(new).encode()
        raise AssertionError(verb)


def run(data: bytes, version: int = 2) -> bytes:
    s = Session(version)
    return b"".join(s.handle(line) + b"\n" for line in split_lines(data))
