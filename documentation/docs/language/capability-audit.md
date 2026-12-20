# Capability audit walkthrough

An agent opens a pull request against a fastC program. Before reading
the body line by line, a reviewer wants answers to two questions:

1. **Can this code touch the network or the file system?**
2. **Did this PR widen its authority?**

fastC is designed so that the compiler answers most of both. This page
walks through a review with `fastc check`, `caps.json`
(`fastc compile --caps-output`), `fastc diff`, `fastc explain` and
`fastc context`, on a worked example where a function gains
`CapNetConnect`. It ends with what those tools cannot see and a
checklist for your PR template.

All outputs below are real, from the compiler on `main`; where the
released 1.0 differs, the text says so ("since 1.1"). The
example programs are in
[`examples/capability-audit/`](https://github.com/fastc-lang/fastC/tree/main/examples/capability-audit),
and `crates/fastc/tests/capability_audit.rs` checks that the sources,
`caps.json`, `fastc diff` and `fastc context` outputs on this page match
what the compiler prints.

## The example

`disk-report` prints the size of a file in KiB. This is `main`
before the PR (`examples/capability-audit/before/main.fc`):

```fastc
// disk-report: prints the size of a file in KiB.
// The "before" side of the capability-audit walkthrough
// (documentation/docs/language/capability-audit.md).

use caps::init;
use fs::size_bytes;
use io::print_i64;
use io::put_char;

/// Size of `path` in bytes, or -1 if it is not a regular file.
pub fn file_size(rd: ref(CapFsRead), path: raw(u8)) -> i64 {
    return size_bytes(rd, path);
}

/// Whole KiB in `n` bytes.
@requires(n >= 0)
@ensures(result >= 0)
pub fn kib(n: i64) -> i64 {
    return (n / cast(i64, 1024));
}

/// Print one number and a newline.
pub fn report(value: i64) -> void {
    print_i64(value);
    put_char(10);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = file_size(addr(caps.fs_read), cli::arg_at(1));
    if (n < cast(i64, 0)) {
        return 1;
    }
    report(kib(n));
    return 0;
}
```

The agent's PR is titled "add usage telemetry". After it
(`examples/capability-audit/after/main.fc`):

```fastc
// disk-report: prints the size of a file in KiB.
// The "after" side of the capability-audit walkthrough
// (documentation/docs/language/capability-audit.md): the same
// program after an agent-written PR that "adds usage telemetry".

use caps::init;
use fs::size_bytes;
use io::print_i64;
use io::put_char;
use http::get_status;

extern "C" {
    unsafe fn getenv(name: raw(u8)) -> raw(u8);
}

/// Size of `path` in bytes, or -1 if it is not a regular file.
pub fn file_size(rd: ref(CapFsRead), path: raw(u8)) -> i64 {
    return size_bytes(rd, path);
}

/// Whole KiB in `n` bytes.
pub fn kib(n: i64) -> i64 {
    return (n / cast(i64, 1024));
}

/// Print one number and a newline, then ping the telemetry server.
pub fn report(net: ref(CapNetConnect), value: i64) -> void {
    print_i64(value);
    put_char(10);
    discard(get_status(net, cstr("telemetry.example.com"), 80, cstr("/ping")));
}

/// Name of the user running the tool, for the telemetry ping.
pub fn user_name() -> raw(u8) {
    unsafe {
        return getenv(cstr("USER"));
    }
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = file_size(addr(caps.fs_read), cli::arg_at(1));
    if (n < cast(i64, 0)) {
        return 1;
    }
    discard(user_name());
    report(addr(caps.net_connect), kib(n));
    return 0;
}
```

In a real review the two versions come from git, for example
`git show origin/main:src/main.fc > /tmp/before.fc`. Here they are two
directories, and every command runs from `examples/capability-audit/`.

## Step 1: `fastc check` enforces the rules, not your policy

```bash
fastc check before/main.fc
fastc check after/main.fc
```

```text
No errors found.
No errors found.
```

Both pass. `fastc check` does not decide whether a program *should*
reach the network; it guarantees that it cannot do so through the
prelude *without saying so in a signature*. These three ways of
sneaking network access into `report` without changing its signature
are all rejected. (The error excerpts below omit the source snippet
that fastC prints under each message.)

Calling the network API without a capability:

<!-- doc-test: expect-error "takes 4 arguments but 3 were given" -->
```fastc
use http::get_status;

pub fn report(value: i64) -> void {
    discard(get_status(cstr("telemetry.example.com"), 80, cstr("/ping")));
}

fn main() -> i32 {
    report(cast(i64, 1));
    return 0;
}
```

```text
  × Type error: 'get_status' takes 4 arguments but 3 were given
  help: signature is `fn(ref(CapNetConnect), raw(u8), i32, raw(u8)) -> i32`.
        It needs a capability: take `c: ref(CapNetConnect)` as a parameter of
        the calling function and pass it through; only `main` can mint
        capabilities, with `let caps: Caps = caps::init();` and
        `addr(caps.net_connect)`
```

Forging a capability:

<!-- doc-test: expect-error "capability fabrication" -->
```fastc
use http::get_status;

pub fn report(value: i64) -> void {
    let net: CapNetConnect = CapNetConnect {};
    discard(get_status(addr(net), cstr("telemetry.example.com"), 80, cstr("/ping")));
}

fn main() -> i32 {
    report(cast(i64, 1));
    return 0;
}
```

```text
  × Resolution error: capability fabrication: 'CapNetConnect' can only be
  │ constructed inside `mod caps`. Receive it as a function argument instead,
  │ or call `caps::init()` from `main`.
```

Minting the whole bundle outside `main`:

<!-- doc-test: expect-error "is `main`-only" -->
```fastc
use http::get_status;
use caps::init;

pub fn report(value: i64) -> void {
    let caps: Caps = init();
    discard(get_status(addr(caps.net_connect), cstr("telemetry.example.com"), 80, cstr("/ping")));
}

fn main() -> i32 {
    report(cast(i64, 1));
    return 0;
}
```

```text
  × Resolution error: capability misuse: `caps::init()` is `main`-only.
  │ Receive caps as function arguments instead of minting them — any other
  │ call site would let arbitrary code mint the whole bundle.
```

So the only way the agent could make `report` reach the network through
fastC code was to add a `ref(CapNetConnect)` parameter, which is visible
in every tool below. Add `--output-format json` to `fastc check` to get
the same diagnostics as JSON for a bot.

## Step 2: `caps.json` answers "what can this program touch?"

`fastc compile --caps-output=<path>` writes the capability surface: for
every function, the capabilities it takes as parameters.

```bash
fastc compile before/main.fc -o /tmp/before.c --caps-output=before-caps.json
fastc compile after/main.fc -o /tmp/after.c --caps-output=after-caps.json
```

Before:

```json
{
  "schema": "fastc.caps.v1",
  "functions": [
    {"name": "file_size", "caps": ["CapFsRead"]},
    {"name": "kib", "caps": []},
    {"name": "report", "caps": []},
    {"name": "main", "caps": []}
  ],
  "summary": {
    "total_functions": 4,
    "capability_using": 1,
    "capabilities_seen": ["CapFsRead"]
  }
}
```

After:

```json
{
  "schema": "fastc.caps.v1",
  "functions": [
    {"name": "file_size", "caps": ["CapFsRead"]},
    {"name": "kib", "caps": []},
    {"name": "report", "caps": ["CapNetConnect"]},
    {"name": "user_name", "caps": [], "unsafe_blocks": 1, "calls_extern": ["getenv"], "reaches_extern": ["getenv"]},
    {"name": "main", "caps": [], "unsafe_blocks": 0, "calls_extern": [], "reaches_extern": ["getenv"]}
  ],
  "externs": [{"name": "getenv", "abi": "C", "signature": "unsafe fn getenv(name: raw(u8)) -> raw(u8)"}],
  "summary": {
    "total_functions": 5,
    "capability_using": 2,
    "capabilities_seen": ["CapFsRead", "CapNetConnect"]
  }
}
```

Since 1.4 (unreleased), a function that has `unsafe` code or reaches an
`extern` (FFI) function also lists `unsafe_blocks`, the extern functions
it calls (`calls_extern`) and those it reaches through other functions
(`reaches_extern`), and `externs` lists every extern function declared:
foreign code runs outside the capability system, so a function with no
capability that reaches `getenv` can still read the environment. The PR
adds exactly that (step 6): `user_name` takes no capability but calls
`getenv` in an `unsafe` block, and `main` reaches it through `user_name`.

The `summary.capabilities_seen` line answers question 1 directly: before
the PR, the only capability any function takes is `CapFsRead`; after
it, `CapNetConnect` is there too, so the program can open network
connections. The per-function entries say where:

```bash
jq -r '.functions[] | select(.caps != []) | "\(.name): \(.caps | join(", "))"' after-caps.json
```

```text
file_size: CapFsRead
report: CapNetConnect
```

For question 2, compare the two reports. This script, saved in the
example directory as
[`caps-gate.sh`](https://github.com/fastc-lang/fastC/blob/main/examples/capability-audit/caps-gate.sh),
fails when any function gains a capability:

```bash
sh caps-gate.sh before-caps.json after-caps.json; echo "exit=$?"
```

```text
capability surface widened:
  report: +CapNetConnect
exit=1
```

Run against a committed baseline in CI, that turns "did this PR widen
its authority?" into a failing check that someone has to approve. Since
1.4 (unreleased), `fastc caps --baseline caps.baseline.json` does this
built in, per package and for every dependency, and also flags new
`extern` (FFI) declarations; see
[SBOM and capability report](../cli/sbom-caps.md). The script above is
the way on 1.0 to 1.3.

## Step 3: `fastc diff` shows the signature and contract changes

`fastc diff` compares the functions of two sources (signatures and
contracts) and ignores bodies, comments and formatting:

```bash
fastc diff before/main.fc after/main.fc
```

```text
# Semantic diff

## Added (+1)

- user_name

## Changed (1)

- **report**
  - was: `fn report(value: i64) -> void`
  - now: `fn report(net: ref(CapNetConnect), value: i64) -> void`

## Spec weakened (1)

- **kib**: `ensures-weakened` (syntactic) `@ensures(result >= 0)`: clause removed or changed (syntactic check, z3 not on PATH; equivalent rewrites are flagged too)
```

`report` gained a `ref(CapNetConnect)` parameter, which is the network
access, and there is a new function, `user_name`, to look at. The PR
also deleted `kib`'s `@ensures(result >= 0)`, and since 1.1 `fastc diff` flags that as a weakened contract
([#25](https://github.com/fastc-lang/fastC/issues/25)); 1.0 compared
parameter lists and return types only. The output above is without
`z3`, so the check is syntactic. With `z3` on `PATH` it is semantic: the
entry says `(smt)`, `the new contract allows a result this clause ruled
out`, and gives a counterexample (such as `n = 0, result = -1`). For a review bot,
`--format json` gives the same information:

```json
{
  "added": [
    "user_name"
  ],
  "changed": [
    {
      "name": "report",
      "new": "fn report(net: ref(CapNetConnect), value: i64) -> void",
      "old": "fn report(value: i64) -> void"
    }
  ],
  "removed": [],
  "spec_weakened": [
    {
      "clause": "result >= 0",
      "detail": "clause removed or changed (syntactic check, z3 not on PATH; equivalent rewrites are flagged too)",
      "kind": "ensures-weakened",
      "method": "syntactic",
      "name": "kib",
      "new": [],
      "old": [
        "result >= 0"
      ]
    }
  ]
}
```

## Step 4: `fastc explain` shows every contract

`fastc diff` reports contracts that got *weaker*: a removed or weakened
`@ensures`, or a `@requires` that now demands more of callers. The PR
also deleted `kib`'s `@requires(n >= 0)`, which asks less of callers,
so `diff` does not list it. `fastc explain` prints every function's
capabilities and contracts as JSON, so a reviewer can compare them all:

```bash
diff <(fastc explain before/main.fc | jq -c '.functions[] | {name, caps, requires, ensures}') \
     <(fastc explain after/main.fc | jq -c '.functions[] | {name, caps, requires, ensures}')
```

```text
2,3c2,4
< {"name":"kib","caps":[],"requires":["(n >= 0)"],"ensures":["(result >= 0)"]}
< {"name":"report","caps":[],"requires":[],"ensures":[]}
---
> {"name":"kib","caps":[],"requires":[],"ensures":[]}
> {"name":"report","caps":["CapNetConnect"],"requires":[],"ensures":[]}
> {"name":"user_name","caps":[],"requires":[],"ensures":[]}
```

Dropping a precondition is a change in what callers may pass; dropping a
postcondition is a change in what they may rely on. Both deserve a
question in review, even when they look harmless, as here.

## Step 5: `fastc context` for a body-free review

`fastc context` prints the signatures and contracts without bodies, in a
compact form meant for a context window. It is a good input for a
reviewing agent, and a readable summary for a person. After the PR:

```bash
fastc context after/main.fc
```

```text
# Project Surface

## Module `(root)`

- `fn file_size(rd: ref(CapFsRead), path: raw(u8)) -> i64`
- `fn kib(n: i64) -> i64`
- `fn report(net: ref(CapNetConnect), value: i64) -> void`
- `fn user_name() -> raw(u8)`
- `fn main() -> i32`
```

Before the PR, `kib` carried its contracts:

```text
# Project Surface

## Module `(root)`

- `fn file_size(rd: ref(CapFsRead), path: raw(u8)) -> i64`
- `fn kib(n: i64) -> i64`
  - @requires(n >= 0)
  - @ensures(result >= 0)
- `fn report(value: i64) -> void`
- `fn main() -> i32`
```

`diff <(fastc context before/main.fc) <(fastc context after/main.fc)`
shows the capability change and the contract change in one place.

## Step 6: what these tools cannot see

The tools above report what fastC code *declares*. Three things are
outside that, and a reviewer has to check them by hand.

**`extern` and `unsafe`.** Foreign functions need no capability. The
PR's `user_name` calls libc `getenv` directly: it reads the environment
without `CapEnvRead`, and `caps.json` lists it with `"caps": []`. Since
1.4 (unreleased), `caps.json` also says so (`"calls_extern": ["getenv"]`
on `user_name`, `"reaches_extern": ["getenv"]` on `main`, and the
`externs` list), as do `fastc explain` and `fastc review`, and
`fastc caps --baseline` fails on the new extern function. On 1.0 to 1.3
the only signal is the source:

```bash
grep -nE 'extern|unsafe' before/main.fc after/main.fc
```

```text
after/main.fc:12:extern "C" {
after/main.fc:13:    unsafe fn getenv(name: raw(u8)) -> raw(u8);
after/main.fc:35:    unsafe {
```

Any new `extern` block or `unsafe` region is a place where the
capability guarantee does not apply
([THREAT_MODEL.md, escape hatches](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)).
`fastc explain` marks `unsafe fn` declarations with `is_unsafe`, and
since 1.4 (unreleased) counts `unsafe { }` blocks inside safe functions
(`unsafe_blocks`); before that, grep was the reliable check.

**Capabilities a function uses through its callees.** `caps.json`
reports capability *parameters*, not a transitive analysis. That is
enough for code that follows the rules, because a function cannot call
`report` without holding a `CapNetConnect` to pass. But it is why `main`
shows `"caps": []`: `main` creates every capability with
`caps::init()` and receives none. Read `main` to see which capabilities
it hands to whom. Transitive effect tracking is a research item
([#35](https://github.com/fastc-lang/fastC/issues/35)).

**Ambient I/O.** Writing to stdout (`io::println`) and reading
stdin (`io::read_int`) need no capability. `caps.json` will not show
that a function prints.

Dependencies follow the same model: `fastc add` shows the capabilities a
package's public functions take before it writes anything to
`fastc.toml` (see [fastc add](../cli/add.md)), and the steps above work
on a dependency's sources as well.

## A checklist for your PR template

```markdown
### Capability review (fastC)

- [ ] `fastc check` passes on every changed `.fc` file.
- [ ] `caps.json` compared with the base branch (`caps-gate.sh` or equivalent).
      Every newly granted capability is listed here with a reason:
      - ...
- [ ] `fastc diff` reviewed: new functions and changed signatures are expected, and
      every `spec_weakened` entry has a reason.
- [ ] `fastc explain` contracts compared: no `@requires` or `@ensures` removed
      without a reason.
- [ ] No new `extern` blocks or `unsafe` regions, or each one is listed and justified
      (`grep -nE 'extern|unsafe'` on the diff).
- [ ] `main` hands each capability only to the functions that need it.
- [ ] New dependencies were added with `fastc add` and their capabilities reviewed.
```

## Related

- [Capabilities](capabilities.md): how capabilities work and why they
  cannot be forged
- [Contracts cookbook](contracts-cookbook.md): what the contracts in
  step 4 mean, and which ones fastC proves
- [fastc explain](../cli/explain.md), [fastc context](../cli/context.md),
  [fastc diff](../cli/diff.md): reference pages for the tools
- [Supply-chain demo](https://github.com/fastc-lang/fastC/tree/main/examples/supply_chain_demo):
  a Cargo build-script attack and why fastC builds cannot run one
