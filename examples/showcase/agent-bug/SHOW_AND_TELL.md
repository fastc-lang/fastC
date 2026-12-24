# An AI agent wrote a packet parser. fastC found the input that overflows the heap.

This function compiles and passes its test. Given a header with `len = 0xFFFFFFFF`, it reads 4 GiB past the end of the buffer. `fastc prove` found that input in about a third of a second, before the code ran.

```fastc
@requires(buf_len <= 65535)
@requires(offset <= buf_len)
@ensures(result >= offset)
@ensures(result <= buf_len)
fn payload_end(buf_len: u32, offset: u32, len: u32) -> u32 {
    let end: u32 = offset + len;
    if (end > buf_len) {
        return offset;
    }
    return end;
}
```

No capability parameter, so `caps.json` shows it can't do I/O. The contracts promise the payload `[offset, result)` is inside the buffer. At V3 the prover refuses it:

```text
PO-e384ec5f07 fn `payload_end` overflow `offset + len`: runtime (it may fire on some path that reaches it (for example buf_len=1 len=4294967295 offset=1), so it stays in)
```

`1 + 4294967295` doesn't fit a `u32`. In fastC (since 1.6) the `+` traps instead of wrapping; in C it wraps to `0` and passes the bounds check. The same C compiles cleanly under `-Wall -Wextra -Werror`; on that input it segfaults, and ASan reports `heap-buffer-overflow ... READ of size 4294967295`.

A `@requires` bounding `len` would push the check onto callers reading `len` off the wire. Fix the body instead:

```fastc
    if (len > (buf_len - offset)) {
        return offset;
    }
    return offset + len;
```

```text
PO-08fd54d0c5  payload_end                  ensures   result >= offset                 proven (smt)
PO-9b260baab2  payload_end                  ensures   result <= buf_len                proven (smt)
```

`fastc build --level V3` refuses the buggy version and accepts the fix, dropping the proven checks from the generated C. Agents get the same report as JSON from the MCP `prove` tool.

Tests check the inputs someone thought of. A contract plus a solver checks every input, and hands the agent something concrete to fix.

**Try it** (needs Rust, z3, cc, python3):

```sh
git clone https://github.com/fastc-lang/fastC && cd fastC
git checkout showcase/agent-bug-demo
cargo build --release -p fastc
examples/showcase/agent-bug/reproduce.sh
```

Write-up with verbatim outputs: [examples/showcase/agent-bug](https://github.com/fastc-lang/fastC/tree/showcase/agent-bug-demo/examples/showcase/agent-bug).

**Status:** this uses 1.x verification features (`fastc prove`, counterexamples, V3) and, since 1.6, checked unsigned arithmetic (RFC 0033): [milestones](https://github.com/fastc-lang/fastC/milestones).
