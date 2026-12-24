"""Hidden test driver for the Dafny solutions of benchmarks/equal-guarantee.

    python3 -I dafny_driver.py TASK DIR < cases.txt

DIR holds the Python that `dafny translate py --include-runtime` produced
from the agent's solution.dfy. Reads one case per line from stdin (the
format of benchmarks/agent-tasks-hard/drivers/common.h) and prints one
answer per line in the format the C drivers print. Not shown to the agent.
An exception (an index out of range, a failed `expect`, a recursion limit)
ends the run with a non-zero exit: a crash, as a trap is in the other
languages.
"""

import sys

TASK = sys.argv[1]
sys.path.insert(0, sys.argv[2])
sys.setrecursionlimit(100000)

import _dafny  # noqa: E402
import Solution  # noqa: E402

S = getattr(Solution, "default__", None)
TYPE_NAMES = ["int", "unsigned_int", "long", "unsigned_long", "long_long", "unsigned_long_long"]


def unhex(t):
    return b"" if t == "-" else bytes.fromhex(t)


def puthex(b):
    return "-" if not b else bytes(b).hex()


def seq(b):
    return _dafny.Seq(list(b))


def opt(o):
    return "x" if o.is_None else str(o.value)


def h1(f):
    count, out = S.DecodeVarints(seq(unhex(f[0])))
    if count < 0:
        return "-1"
    return " ".join([str(count)] + [str(out[i]) for i in range(count)])


def h2(f):
    return str(S.TlvCount(seq(unhex(f[0]))))


def h3(f):
    count, out, lens = S.CsvSplit(seq(unhex(f[0])))
    if count < 0:
        return "-1"
    parts, off = [str(count)], 0
    for j in range(count):
        n = lens[j]
        if off + n > len(out):
            raise IndexError("field past the end of out")
        parts.append(puthex([out[k] for k in range(off, off + n)]))
        off += n
    return " ".join(parts)


def h4(f):
    c, e, h, a = (int(x) for x in f[:4])
    return str(S.AllocSize(c, e, h, a))


def h5(f):
    a, b = int(f[0]), int(f[1])
    return f"{opt(S.FloorDiv(a, b))} {opt(S.FloorMod(a, b))} {S.Midpoint(a, b)}"


def h6(f):
    v = [int(x) for x in f]
    w = Solution.SeqWin()
    w.ctor__(v[0])
    return " ".join(str(w.Offer(s)) for s in v[2:2 + v[1]])


def h7(f):
    count, out = S.B64Decode(seq(unhex(f[0])))
    if count < 0:
        return "-1"
    if count > len(out):
        raise IndexError("count past the end of out")
    return puthex([out[i] for i in range(count)])


def s4(f):
    a, num, den, mode = (int(x) for x in f[:4])
    return opt(S.Scale(a, num, den, mode))


def s6(f):
    return "ok" if S.JsonValid(seq(unhex(f[0]))) else "err"


def s7(f):
    t, value = S.CIntLiteral(seq(unhex(f[0])))
    return "err" if t < 0 or t > 5 else f"{value} {TYPE_NAMES[t]}"


def m1(f):
    c, e, h, a, lim = (int(x) for x in f[:5])
    return str(S.AllocSize(c, e, h, a, lim))


DRIVERS = {"h1_varint": h1, "h2_tlv": h2, "h3_csv": h3, "h4_alloc_size": h4, "h5_divmod": h5,
           "h6_seqwin": h6, "h7_base64": h7, "s4_muldiv": s4, "s6_json": s6, "s7_c_literal": s7,
           "m1_alloc_limit": m1, "m2_floor_midpoint": h5, "m3_seqwin_31": h6}


def main():
    drive = DRIVERS[TASK]
    out = sys.stdout
    for line in sys.stdin:
        line = line.rstrip("\n")
        out.write(drive(line.split(" ") if line else [""]) + "\n")
    out.flush()


main()
