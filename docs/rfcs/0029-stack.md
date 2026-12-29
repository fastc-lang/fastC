# RFC 0029: Static stack limits

- Discussion: [#296](https://github.com/fastc-lang/fastC/issues/296)
- Status: draft

## Motivation

[RFC 0005](0005-panics-never-and-examples.md) and [RFC 0014](0014-v3-no-runtime-traps.md) leave stack exhaustion to the caller. A task with 4 KiB available needs a byte bound. Even a trap-free leaf can have a large local array. Counting source locals misses spills, padding, saved registers and compiler-generated calls.

## Design

<!-- doc-test: stack -->
```fastc
@stack(<= 4096)
fn task() -> i32 { return 0; }

fn main() -> i32 { return task(); }
```

The limit is a nonnegative integer literal in bytes, inclusive, per emitted function. The entry for `main` includes the C entry wrapper. Run `fastc stack FILE [--output-format text|json]` for every emitted user function. JSON maps function names to `bytes`, `limit` and `reason`. Unknown sizes have null bytes and an explanation. A limit requires a finite result within budget at every verification level. Missing compiler evidence fails the analysis. Unannotated code incurs no extra compiler invocation unless explicitly queried.

## Evidence and scope

Use the bundled runtime and host Linux x86-64 GCC or Clang via `cc -O0 -m64 -mno-red-zone -fno-optimize-sibling-calls -fstack-usage -S`. Trust this compiler's static frame reports and ELF assembly conventions. Read direct calls from the same assembly, including runtime and compiler helpers. Charge eight additional bytes per activation for a return address even when already counted. Disabling the red zone prevents a leaf using space below the reported stack pointer.

On Windows x64 use `clang --target=x86_64-pc-windows-msvc -fverbose-asm` with the same analysis flags. The COFF profile trusts Clang's function boundary comments and requires a matching assembly label, including for leaves without `.seh_proc`. The caller frame includes outgoing shadow space. Calls to external stack probes, CRT and Win32 functions remain unresolved. In particular the current `main` wrapper initializes binary streams and command-line arguments, so a Windows `@stack` claim on `main` fails. The limit on `task` above excludes that wrapper.

A leaf costs its frame. A caller costs its frame plus the maximum child cost because only one callee is active at a time. Induction from leaves proves the sum bounds every synchronous call chain. Count all branches. Reject missing, ambiguous or dynamic frames, external and indirect calls, unsupported transfers and arithmetic overflow.

For direct recursion, require a proven RFC 0018 termination verdict without trusted assumptions, `@requires` or `@implements`, and a single `@decreases(n)` where `n` is a `u8`, `u16` or `u32` parameter. With width `w`, at most `2^w` activations can coexist: their entry values strictly decrease and include at most one zero. Multiply the frame including its return address by that depth with checked arithmetic, remove only the self edges, then add the maximum remaining callee cost once. Multiple self calls in one activation run sequentially. Mutual cycles, unsupported measures and their callers remain unknown.

The ledger drops the stack entry for a panic claim only when that run computed a bound for the function. The caller must provision that space. Startup, signal handlers, stack already in use, different compiler flags, headers and targets are outside the claim. No runtime check is elided. An assembly-level test compares the observed stack pointer change to the bound.

## Compatibility, cost and alternatives

Additive minor release under VERSIONING.md. This follows DIRECTION.md by exposing unknowns and never executing the submitted program. One C compilation per analysis, linear graph storage and one traversal with ordered map lookups. Annotated builds skip whole-output cache storage until keys include compiler identity. Runtime high-water marks alone miss untaken paths. A portable constant per source function cannot account for ABI and backend choices.

## Open questions

How should builds bind evidence to arbitrary final link profiles? `cl.exe` and Pancake need their own trusted frame and call evidence.
