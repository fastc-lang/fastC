"""Check that a green long-mode libtest actually exercised its full shard."""

from pathlib import Path
import re
import sys


def check(log, programs, seed, shard):
    # env_num in the harness would silently fall back to its built-in seed.
    if not re.fullmatch(r"(?:[0-9]+|0x[0-9a-fA-F]+)", seed) or int(
        seed, 16 if seed.startswith("0x") else 10
    ) >= 2**64:
        raise ValueError("the seed must be a decimal or hexadecimal u64")
    index, count = map(int, shard.split("/"))
    if not 0 <= index < count <= programs:
        raise ValueError(f"invalid shard {shard} for {programs} programs")
    n = len(range(index, programs, count))
    log = re.sub(r"\x1b\[[0-9;]*m", "", log)
    for marker in (
        f"soundness: {programs} programs, seed {seed}, compilers gcc,clang,zigcc, opt O0,O2",
        f"soundness (@panics(never)): {n} programs,",
        f"soundness: {n} programs (",
        f"soundness: finished {n}/{n} programs",
        "runs under 5 other compiler/optimisation builds",
        "test result: ok. 2 passed; 0 failed; 0 ignored;",
    ):
        if log.count(marker) != 1:
            raise ValueError(f"{shard}: expected one occurrence of {marker!r}")
    # With --nocapture and one test thread, the harness's stderr can
    # appear between libtest's prefix and its `ok` on the merged stream.
    for name in ("proven_never_panics_functions_never_trap",
                 "proven_obligations_never_fail_at_runtime"):
        prefix = f"test {name} ... "
        passed = re.escape(prefix) + r"(?:(?:soundness|note:)[^\n]*\n)*ok$"
        if log.count(prefix) != 1 or not re.search(passed, log, re.MULTILINE):
            raise ValueError(f"{shard}: missing or duplicate pass for {name}")
    if not re.search(r"\b[1-9][0-9]* inputs compared with the VIR evaluator", log):
        raise ValueError(f"{shard}: missing VIR comparisons")
    if re.search(r"note: C compiler .* not found, skipped|skipping: (no C compiler|z3 not on PATH)", log):
        raise ValueError(f"{shard}: missing tool")
    print(f"Validated shard {shard}: {n} programs, both modes, six builds and VIR.")


if __name__ == "__main__":
    path, programs, seed, shard = sys.argv[1:]
    check(Path(path).read_text(encoding="utf-8", errors="replace"), int(programs), seed, shard)
