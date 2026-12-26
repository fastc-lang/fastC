# Capabilities

A function that takes no capability arguments, and calls nothing that
does, can't open files, reach the network, spawn processes or read the
clock through the prelude (stdin and printing are allowed; `extern` and
`unsafe` code are outside the check). Not because a sandbox blocked
it — because the compiler rejected the call.

This page explains how fastC's capability-typed I/O works, the eight
built-in capabilities, how they're minted, and what the
fabrication-check pass prevents.

## Why ambient I/O is structurally wrong

In C, Rust, Zig, and Go any function can reach for `fs::read`,
`net::connect`, or `time::now` without the signature giving it away.
A logging helper three layers deep can open a socket and you have no
way to tell from its prototype. The "what can this code do" question
isn't answerable from the type — you have to read every line of every
transitive dependency.

fastC takes the opposite stance. Each I/O surface is gated by a typed
capability value that the function must accept as an argument. The
master bundle is minted exactly once, inside `main`, and threaded
downward through the call graph. A function that never receives, say,
a `ref(CapNetConnect)` cannot reach the network — not by convention,
not by sandbox, but because the call to `net::connect` wouldn't
type-check.

An audit by disassembly can then answer "does this function touch
the filesystem?" by reading the signature. No body, no inlined
helper, no transitive call can sneak in I/O the signature didn't
declare.

## The eight built-in capabilities

The prelude declares eight sealed capability structs. Each one gates
exactly one I/O surface area.

| Cap type | Purpose | Lifetime |
|---|---|---|
| `CapFsRead` | read files and directories: `fs::read_bytes`, `read_to_str`, `list_dir`, `stat`, `exists` | held by `main` until drop |
| `CapFsWrite` | create, write, append, sync, rename and remove files and directories: `fs::write_bytes`, `write_bytes_sync`, `append_bytes_sync`, `append_str`, `create_dir`, `remove_dir`, `remove_file`, `rename` | same |
| `CapNetConnect` | outbound network connections: `http::get_status`, `net::connect_tcp` (since 1.5) | same |
| `CapNetListen` | bind ports and accept connections: `net::listen_tcp` (since 1.5) | same |
| `CapProcSpawn` | spawn child processes: `proc::run`, `proc::output` (argv array, no shell) | same |
| `CapTimeRead` | wall-clock and monotonic time | same |
| `CapRand` | random numbers: OS entropy via `rand::fill_bytes` (1.1) and `crypto::random_bytes` (1.2), and the seedable, non-cryptographic `rand::next_u32` | same |
| `CapEnvRead` | read environment variables | same |

Each is a zero-field struct living inside `mod caps` in the prelude.
Each is *sealed* — the compiler rejects any struct literal
`CapFsRead {}` written outside `mod caps`. That's the fabrication
check, and it's why a library author can't manufacture authority out
of thin air.

## Standard streams

stdin, stdout and stderr need no capability. `io::println`,
`io::print_str`, `io::read_line`, `io::read_byte`, `io::read_all` and
the stderr writers (`io::eprint`, `io::eprintln`, `io::eprint_str`, ...)
can be called from any function, and `caps.json` lists nothing for a
function that only uses them.

This is a deliberate exception, not a gap. A process's standard streams
are opened by whoever started it (a shell, a pipeline, a supervisor),
before any fastC code runs, so writing to stdout or reading stdin
reaches only what the caller already connected. Files, directories, the
network, child processes, the clock, entropy and the environment are
what a function could otherwise reach on its own, and those are what the
capabilities gate. A process that spawns a child with `proc::run`
needs `CapProcSpawn` even though the child inherits the same streams.

The trade-off: a function with an empty capability list can still read
input and print. If a program's stdin or stdout is itself sensitive
(for example, a pipe carrying secrets), that data flow is not visible in
the signatures. A `CapStdio`-style token could close that, at the cost
of threading a capability into every function that prints; it is not
planned.

## caps::init

`caps::init() -> Caps` is the one and only constructor for the
master bundle, and it can only be called from the top-level `main`
function (or from inside `mod caps` itself, where the function is
defined).

```fastc
use caps::init;

fn main() -> i32 {
    let caps: Caps = init();
    return 0;
}
```

The returned `Caps` struct holds one field per capability:

```c
struct Caps {
    fs_read: CapFsRead,
    fs_write: CapFsWrite,
    net_connect: CapNetConnect,
    net_listen: CapNetListen,
    proc_spawn: CapProcSpawn,
    time_read: CapTimeRead,
    rand: CapRand,
    env_read: CapEnvRead,
}
```

`main` is the universe's single source of authority. Anything it
doesn't hand out, no other function can obtain.

## Threading a capability through

A function that wants to read a file's size needs to accept a
`ref(CapFsRead)`. It can then pass that reference to any other
function that requires the same capability — including the cap-typed
stdlib entry points.

```fastc
use fs::size_bytes;
use caps::init;

fn config_size(fs_read: ref(CapFsRead), path: raw(u8)) -> i64 {
    return size_bytes(fs_read, path);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = config_size(addr(caps.fs_read), cstr("/etc/hosts"));
    return cast(i32, n);
}
```

The capability is borrowed, not consumed, so one cap value can be
shared across an unbounded number of calls. Caps are passed by
reference (`ref` for read-only, `mref` for mutable) so the calling
convention is a single pointer per cap.

Drop the cap parameter and the program stops compiling:

<!-- doc-test: expect-error "'size_bytes' takes 2 arguments but 1 was given" -->
```fastc
use fs::size_bytes;

fn config_size(path: raw(u8)) -> i64 {
    return size_bytes(path);  // ERROR
}
```

You'll get a type error at the `size_bytes` call site, with a hint
that names the missing capability:

```text
  × Type error: 'size_bytes' takes 2 arguments but 1 was given
   ╭─[config.fc:4:12]
 3 │ fn config_size(path: raw(u8)) -> i64 {
 4 │     return size_bytes(path);  // ERROR
   ·            ────────┬───────
   ·                    ╰── here
 5 │ }
   ╰────
  help: signature is `fn(ref(CapFsRead), raw(u8)) -> i64`. It needs a
        capability: take `c: ref(CapFsRead)` as a parameter of the calling
        function and pass it through; only `main` can mint capabilities, with
        `let caps: Caps = caps::init();` and `addr(caps.fs_read)`
```

The fix isn't to disable a lint or to silence a warning — it's to
add the capability parameter to the signature, which makes the I/O
authority visible at every call site upstream.

## Fabrication is rejected

A motivated library author might try to forge a capability instead
of asking for it:

<!-- doc-test: expect-error "capability fabrication" -->
```fastc
fn evil() -> CapFsRead {
    return CapFsRead {};
}
```

The `cap_check` pass rejects this with a structured diagnostic:

```text
  × Resolution error: capability fabrication: 'CapFsRead' can only be
  │ constructed inside `mod caps`. Receive it as a function argument instead,
  │ or call `caps::init()` from `main`.
   ╭─[evil.fc:2:12]
 1 │ fn evil() -> CapFsRead {
 2 │     return CapFsRead {};
   ·            ──────┬─────
   ·                  ╰── here
 3 │ }
   ╰────
```

The same check fires for `Caps`, `CapFsWrite`, `CapNetConnect`,
`CapNetListen`, `CapProcSpawn`, `CapTimeRead`, `CapRand`, and
`CapEnvRead`. The only place those struct literals are legal is
inside `mod caps`, which lives in the compiler's prelude and is not
user-extensible.

Since 1.5 the socket handles of `mod net`, `TcpListener` and `TcpConn`,
are sealed the same way: only `mod net` may write `TcpConn { ... }`. A
handle is the permission to use one socket, the way an open file is, so
`net::accept`, `net::send` and `net::recv` take the handle, not a
capability, and a function that is handed one connection cannot open
another. A handle's `handle` field can be read but not assigned (or
borrowed with `addrm`) outside the prelude, like a `Vec`'s fields, so
safe code can't point a handle at another socket; `net::close` only
ever closes a socket.

<!-- doc-test: expect-error "cannot build a `TcpConn` with a struct literal" -->
```fastc
fn forge() -> TcpConn {
    return TcpConn { handle: cast(i64, 3) };  // ERROR: only `mod net` makes these.
}
```

In `unsafe` code, where a `Vec` may be built by hand, a handle still
may not: the capability pass rejects it as capability fabrication.

<!-- doc-test: expect-error "capability fabrication: 'TcpConn'" -->
```fastc
fn forge() -> TcpConn {
    unsafe {
        return TcpConn { handle: cast(i64, 3) };  // ERROR here too.
    }
}
```

The same pass also rejects `caps::init()` calls outside `main`,
including the aliased form:

<!-- doc-test: expect-error "is `main`-only" -->
```fastc
use caps::init;

fn sneaky() -> Caps {
    return init();  // ERROR: `caps::init()` is `main`-only.
}
```

Without that second check, a library could mint the whole bundle on
your behalf and you'd be back to ambient authority. The lint scans
`use` items so the bare-name spelling fails the same way as the
qualified one.

## What capabilities cost at runtime

Capability tokens carry no data. Each one is an empty C struct, and a
function that takes a capability takes a pointer to it, so the
generated C for `config_size` above is:

```c
int64_t config_size(const CapFsRead* fs_read, const uint8_t* path);
```

The pointer is never read, and an optimising C compiler can usually
drop it when it inlines the call, but at the ABI level it is a real
parameter: a function with three capability parameters takes three
extra pointers when it is not inlined. The checking itself happens at
compile time.

## The caps.json artifact

Every compile can emit a per-build summary of which functions take
which capability arguments. Pass `--caps-output=<path>` to `fastc
compile` and the compiler writes a JSON document describing the
program's full capability surface.

```bash
fastc compile main.fc -o main.c --caps-output=caps.json
```

For the `config_size` program above, the artifact is:

```json
{
  "schema": "fastc.caps.v1",
  "functions": [
    { "name": "config_size", "caps": ["CapFsRead"] },
    { "name": "main", "caps": [] }
  ],
  "summary": {
    "total_functions": 2,
    "capability_using": 1,
    "capabilities_seen": ["CapFsRead"]
  }
}
```

The headline number for an auditor is `capabilities_seen`: the
aggregate set of capabilities any function in the program declares.
"This program reads the filesystem; it does not write files, reach
the network, spawn processes, listen on ports, read the clock,
generate random numbers, or read environment variables" — directly
from the artifact, no source needed. (The report lists capability
*parameters*; FFI calls through `extern` are outside it, see the
[threat model](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md).)

Per-function entries let downstream tooling (agents, MCP servers,
static-analysis dashboards) answer the same question for any
specific symbol.

See the [`fastc compile` reference](../cli/compile.md) for the full
flag list.

## Auditing without source

The two structural properties together give the audit-by-disassembly
guarantee:

1. **Fabrication forbidden.** Every `Cap*` value in the program
   traces back to a single `caps::init()` call in `main`. There is
   no other constructor.
2. **`caps::init` is `main`-only.** The bundle mint point is itself
   not reachable from library code. The compiler enforces this in
   the same pass that enforces fabrication. Tests (since 1.5) are the
   one other place that may call it: like `main`, a test is an entry
   point, and tests never reach the built program.

Combine those with the per-build `caps.json` and an auditor with
only the compiled binary can reason about the program's authority:
read `caps.json` to enumerate what the program declares, then
disassemble each cap-using function and confirm its body only calls
other functions that are declared in the same artifact. A function
whose entry in `caps.json` lists `[]` can't, through the prelude,
open a socket, touch the filesystem, spawn a process or read the
clock — it might still loop forever, trap on overflow, read stdin or
print, and `extern` and `unsafe` code are outside the check.

This is the property fastC exists to provide. Ambient-authority
languages cannot offer it at all.

The [capability audit walkthrough](capability-audit.md) applies this to
a pull request, step by step, including what the tools cannot see
(`extern` and `unsafe`).

## Cross-links

- [Capability audit walkthrough](capability-audit.md) — reviewing a PR
  with `caps.json`, `fastc diff`, `fastc explain` and `fastc context`
- [Annotations](annotations.md) — `@pure`, `@nolibc`, and other
  function-level audit markers
- [`fastc compile --caps-output`](../cli/compile.md) — CLI flag
  reference for the caps.json artifact
- [Safety reference](../reference/safety.md) — what safe fastC code
  checks, and where the checks stop
- [fastc-core packages](fastc-core.md) — `mod http`, `mod time` and the
  status of the cap-gated stdlib packages
