"""Hidden integration tests for minikv: scripted scenarios and a seeded
differential fuzzer. Expected output always comes from `model.run`.

Agents never see this directory. Each case has a name, a tag (the module
or cross-module invariant it mostly exercises) and input bytes. Standard
library only.
"""

from __future__ import annotations

import random

AUTH = b"AUTH opensesame\n"


def _keys(n: int, prefix: bytes = b"k") -> list[bytes]:
    return [prefix + str(i).encode() for i in range(n)]


def scenarios() -> list[tuple[str, str, bytes]]:
    """(name, tag, input) for every scripted scenario."""
    out: list[tuple[str, str, bytes]] = []

    def add(name: str, tag: str, data: bytes) -> None:
        out.append((name, tag, data))

    add("basic_session", "integration",
        b"GET a\n" + AUTH + b"SET a 1\nGET a\nDEL a\nGET a\nDEL a\n")
    add("no_trailing_newline", "integration", AUTH + b"SET a b\nGET a")
    add("crlf_lines", "proto/crlf", b"AUTH opensesame\r\nSET k v\r\nGET k\r\nINCR n 5\r\nDEL k\r\n")
    add("crlf_only_on_some", "proto/crlf", AUTH + b"SET k v\r\nGET k\nGET k\r\n")
    add("lone_cr_inside", "proto/crlf", AUTH + b"SET k v\rw\nGET k\r\r\n")
    add("verbs_case", "proto", AUTH + b"get a\nSet a b\nGET a\nAUTHX x\nTICKS 1\n")
    add("spacing", "proto", AUTH + b" GET a\nGET a \nGET  a\n\nSET a\nSET a b c\nGET\n")
    add("key_bytes", "proto",
        AUTH + b"SET a_b.c:d-e 1\nGET a_b.c:d-e\nSET a/b 1\nSET a\x00b 1\nSET \xc3\xa9 1\nSET a+b 1\n")
    add("value_bytes", "proto",
        AUTH + b"SET k !~\nGET k\nSET k a\x7fb\nSET k a\x01\nSET k \x80\n")
    add("key_length_boundary", "proto/limits",
        AUTH + b"SET " + b"k" * 32 + b" v\nGET " + b"k" * 32 + b"\nSET " + b"k" * 33 + b" v\nGET " + b"k" * 33 + b"\n")
    add("value_length_boundary", "proto/limits",
        AUTH + b"SET k " + b"v" * 64 + b"\nGET k\nSET k " + b"v" * 65 + b"\nGET k\n")
    add("token_length_boundary", "proto/limits", b"AUTH " + b"t" * 64 + b"\nAUTH " + b"t" * 65 + b"\n" + AUTH)
    long_line = b"SET k " + b"v" * 250
    add("line_length_boundary", "proto/limits",
        AUTH + long_line[:256] + b"\n" + long_line[:257] + b"\n" + b"X" * 5000 + b"\n" + b"GET k\n")
    add("line_257_crlf", "proto/limits", AUTH + b"GET " + b"k" * 252 + b"\r\n" + b"GET " + b"k" * 253 + b"\r\n")
    add("toolong_vs_parse", "proto/limits",
        AUTH + b"SET " + b"k" * 40 + b"/ v\nSET " + b"k" * 40 + b" v\nSET k " + b"v" * 70 + b" \n")
    add("tick_numbers", "codec",
        b"TICK 0\nTICK 007\nTICK 4294967295\nTICK 4294967296\nTICK 99999999999\nTICK -1\nTICK +1\nTICK 1x\n")
    add("incr_basic", "codec", AUTH + b"INCR n 5\nINCR n 10\nGET n\nINCR n 0\n")
    add("incr_overflow", "codec",
        AUTH + b"INCR n 4294967295\nINCR n 1\nGET n\nINCR m 4294967296\nINCR m 0004\n")
    add("incr_type", "codec+store",
        AUTH + b"SET n 007\nINCR n 1\nSET n abc\nINCR n 1\nSET n 4294967296\nINCR n 0\nSET n 12\nINCR n 1\n")
    add("incr_negative", "spec-change",
        AUTH + b"INCR n 10\nINCR n -3\nINCR n -7\nINCR n -1\nGET n\nINCR m -0\n")
    add("incr_negative_bounds", "spec-change",
        AUTH + b"INCR n 4294967295\nINCR n -4294967295\nINCR n -4294967296\nINCR n --1\nINCR n -\nINCR n -01\n")
    add("auth_lockout", "guard",
        b"AUTH a\nAUTH b\nGET k\nAUTH c\nAUTH opensesame\nTICK 1\nGET k\n")
    add("auth_reset", "guard",
        b"AUTH a\nAUTH b\n" + AUTH + b"AUTH c\nAUTH d\nGET k\n" + AUTH + b"GET k\n")
    add("auth_wrong_deauths", "guard", AUTH + b"SET k v\nAUTH nope\nGET k\n" + AUTH + b"GET k\n")
    add("auth_ct_lengths", "guard", b"AUTH opensesam\nAUTH opensesamee\nAUTH Opensesame\n" + AUTH)
    add("bucket_drain", "guard", AUTH + b"GET a\n" * 12)
    add("bucket_refill_boundary", "guard",
        AUTH + b"GET a\n" * 10 + b"TICK 199\nGET a\nTICK 1\nGET a\nGET a\n")
    add("bucket_carry_reset_when_full", "guard",
        b"TICK 199\n" + AUTH + b"GET a\n" * 9 + b"TICK 1\nGET a\nTICK 198\nGET a\nTICK 1\nGET a\n")
    add("bucket_tick_overflow", "guard",
        AUTH + b"GET a\n" * 10 + b"TICK 4294967295\nTICK 4294967295\n" + b"GET a\n" * 11)
    add("bucket_carry_wrap", "guard",
        AUTH + b"GET a\n" * 10 + b"TICK 199\nTICK 4294967295\n" + b"GET a\n" * 11)
    add("limit_before_auth", "guard", b"AUTH x\n" * 2 + b"GET a\n" * 9 + b"AUTH opensesame\n")
    add("tick_free_and_unauthed", "guard", b"TICK 5\n" * 3 + b"GET a\n")
    add("parse_errors_cost_nothing", "guard",
        AUTH + b"get a\n" * 20 + b"GET a\n" * 9 + b"GET a\n")
    add("locked_beats_parse", "guard", b"AUTH a\nAUTH b\nAUTH c\nget\n" + b"X" * 300 + b"\nTICK 1\n")

    # The store: capacity, replacement, deletion and reuse of space.
    data = AUTH + b"TICK 4294967295\n"
    for k in _keys(64):
        data += b"SET " + k + b" v\nTICK 200\n"
    data += b"SET extra v\nTICK 200\nSET k0 w\nTICK 200\nGET k0\nTICK 200\nDEL k5\nTICK 200\nSET extra v\nTICK 200\nGET extra\nTICK 200\nSET more v\n"
    add("store_full_and_reuse", "store", data)
    data = AUTH
    for i in range(300):
        k = b"k" + str(i % 70).encode()
        data += b"TICK 200\n"
        data += (b"SET " + k + b" " + str(i).encode() + b"\n") if i % 3 else (b"DEL " + k + b"\n")
    data += b"TICK 4294967295\n" + b"".join(b"TICK 2000\nGET k" + str(i).encode() + b"\n" for i in range(70))
    add("store_churn", "store", data)
    data = AUTH + b"TICK 4294967295\n"
    for k in _keys(64):
        data += b"INCR " + k + b" 1\nTICK 200\n"
    data += b"INCR new 1\nTICK 200\nINCR k3 1\nTICK 200\nGET k3\n"
    add("incr_when_full", "codec+store", data)
    add("store_prefix_keys", "store",
        AUTH + b"SET ab 1\nSET a 2\nSET abc 3\nGET a\nGET ab\nGET abc\nDEL ab\nGET a\nGET abc\nGET ab\n")
    add("store_case_sensitive", "store", AUTH + b"SET Key 1\nGET key\nGET Key\nGET KEY\n")
    return out


# ---------------------------------------------------------------------------
# Differential fuzzing
# ---------------------------------------------------------------------------

VERBS = [b"AUTH", b"SET", b"GET", b"DEL", b"INCR", b"TICK"]
KEY_POOL = [b"a", b"b", b"k1", b"k2", b"x.y", b"_", b"A", b"a" * 32]
VALUE_POOL = [b"v", b"1", b"0", b"42", b"007", b"4294967295", b"4294967296", b"x" * 64, b"!~"]
NUM_POOL = [b"0", b"1", b"199", b"200", b"201", b"1000", b"4294967295", b"4294967296", b"007",
            b"99999999999", b""]


def _arg(rng: random.Random, kind: str) -> bytes:
    if kind == "key":
        return rng.choice(KEY_POOL + [b"k" + str(rng.randrange(80)).encode()] * 4)
    if kind == "value":
        return rng.choice(VALUE_POOL)
    if kind == "token":
        return rng.choice([b"opensesame"] * 12 + [b"nope", b"opensesam", b"opensesame!"])
    if kind == "number":
        return rng.choice(NUM_POOL)
    if kind == "delta":
        n = rng.choice(NUM_POOL)
        return (b"-" + n) if rng.random() < 0.3 else n
    raise ValueError(kind)


KINDS = {b"AUTH": ["token"], b"SET": ["key", "value"], b"GET": ["key"], b"DEL": ["key"],
         b"INCR": ["key", "delta"], b"TICK": ["number"]}


def _mutate(rng: random.Random, line: bytes) -> bytes:
    op = rng.randrange(9)
    b = bytearray(line)
    if op == 0 and b:
        b[rng.randrange(len(b))] = rng.randrange(256)
    elif op == 1:
        b.insert(rng.randrange(len(b) + 1), rng.choice(b" \r\t\x00-0"))
    elif op == 2 and b:
        del b[rng.randrange(len(b))]
    elif op == 3:
        b += b"\r"
    elif op == 4:
        b = bytearray(line.lower())
    elif op == 5:
        b += b" " + rng.choice(VALUE_POOL)
    elif op == 6:
        b += b"z" * rng.choice([1, 30, 64, 200, 260])
    elif op == 7:
        b = bytearray(b" " + line)
    else:
        b = bytearray(line.replace(b" ", b"  ", 1))
    return bytes(b).replace(b"\n", b"")


def fuzz_stream(seed: int, lines: int = 200) -> bytes:
    """A request stream from a grammar with mutations; authenticates and
    ticks often, so that most requests reach the commands."""
    rng = random.Random(seed)
    out = [b"AUTH opensesame"] if rng.random() < 0.9 else []
    for _ in range(lines):
        r = rng.random()
        if r < 0.25:
            out.append(b"TICK " + rng.choice([b"2000"] * 4 + [b"200", b"199", b"1", b"4294967295"]))
            continue
        verb = rng.choice(VERBS[1:] * 3 + VERBS[:1])
        line = verb + b"".join(b" " + _arg(rng, k) for k in KINDS[verb])
        if rng.random() < 0.15:
            line = _mutate(rng, line)
        out.append(line)
    data = b"\n".join(out)
    return data + (b"\n" if rng.random() < 0.9 else b"")


def fuzz_cases(n: int, base_seed: int = 20261221) -> list[tuple[str, str, bytes]]:
    return [(f"fuzz_{i:03d}", "fuzz", fuzz_stream(base_seed + i)) for i in range(n)]
