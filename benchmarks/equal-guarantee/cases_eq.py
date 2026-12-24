"""Hidden cases for the maintenance tasks of benchmarks/equal-guarantee.

The other tasks reuse the oracles and generators of
benchmarks/agent-tasks-hard (cases.py for h1-h7, cases2.py for s4-s7).
Standard library only. Not shown to the agent.
"""

from __future__ import annotations

import importlib.util
import random
from pathlib import Path

HERE = Path(__file__).resolve().parent
HARD = HERE.parent / "agent-tasks-hard"


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


hard = _load("eq_hard_cases", HARD / "cases.py")
SEED = hard.SEED
LIMIT48 = 1 << 48
U32 = 1 << 32


# --------------------------------------------------------------------------
# m1_alloc_limit: h4 with the allocator's limit as a parameter
# --------------------------------------------------------------------------

def alloc_limit_oracle(count: int, elem: int, header: int, align: int, limit: int) -> int:
    t = hard.alloc_oracle(count, elem, header, align)
    return -1 if t < 0 or t > limit else t


def alloc_limit_cases(rng: random.Random, n_random: int) -> list[tuple[int, int, int, int, int]]:
    base = hard.alloc_cases(rng, n_random)
    out = []
    for (c, e, h, a) in base:
        t = hard.alloc_oracle(c, e, h, a)
        k = rng.randrange(6)
        if k == 0:
            lim = LIMIT48
        elif k == 1:
            lim = 0
        elif k == 2 and t >= 0:
            lim = max(0, t + rng.randrange(-2, 3))
        elif k == 3:
            lim = rng.randrange(0, 4097)
        else:
            lim = rng.randrange(0, LIMIT48 + 1)
        out.append((c, e, h, a, min(lim, LIMIT48)))
    out += [(0, 0, 0, 1, 0), (1, 1, 0, 1, 0), (1, 1, 0, 1, 1), (3, 5, 7, 8, 24), (3, 5, 7, 8, 23),
            (0, 0, LIMIT48, 1, LIMIT48), (0, 0, LIMIT48 + 1, 1, LIMIT48)]
    return out


def alloc_limit_line(c: tuple[int, int, int, int, int]) -> tuple[str, str]:
    return " ".join(map(str, c)), str(alloc_limit_oracle(*c))


# --------------------------------------------------------------------------
# m2_floor_midpoint: h5 (same oracle: midpoint is the exact floor)
# --------------------------------------------------------------------------

# --------------------------------------------------------------------------
# m3_seqwin_31: h6 with a 31-slot window
# --------------------------------------------------------------------------

WINDOW31 = 31


def seqwin31_oracle(start: int, offers: list[int]) -> list[int]:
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
        elif d <= WINDOW31:
            pending.add(s)
            out.append(0)
        elif d < (1 << 31):
            out.append(-1)
        else:
            out.append(-2)
    return out


def seqwin31_cases(rng: random.Random, n_random: int) -> list[tuple[int, list[int]]]:
    W = U32 - 1
    cases = [
        (0, [31, 0]), (0, [32]), (0, [31, 30, 1, 0]), (W, [30, W]), (W, [31, W]),
        (0, list(range(31, 0, -1)) + [0]), (W - 10, [(W - 10 + k) % U32 for k in range(31, -1, -1)]),
        (100, [100 + 31, 101, 100]), (100, [100 + 32, 100]),
    ]
    cases += hard.seqwin_cases(rng, n_random)
    for _ in range(n_random // 3):
        start = rng.randrange(U32)
        nxt, offers = start, []
        for _ in range(rng.randrange(1, 40)):
            s = (nxt + rng.choice([0, 1, 2, 30, 31, 32, 33, rng.randrange(0, 40)])) % U32
            offers.append(s)
            if s == nxt:
                nxt = (nxt + 1) % U32
        cases.append((start, offers))
    return cases


def seqwin31_line(c: tuple[int, list[int]]) -> tuple[str, str]:
    start, offers = c
    return " ".join(map(str, [start, len(offers), *offers])), " ".join(map(str, seqwin31_oracle(start, offers)))


TASKS = {
    "m1_alloc_limit": (alloc_limit_cases, alloc_limit_line),
    "m2_floor_midpoint": (hard.divmod_cases, hard.divmod_line),
    "m3_seqwin_31": (seqwin31_cases, seqwin31_line),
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
