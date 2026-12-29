# fastc stack

*Since 1.6, [RFC 0029](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0029-stack.md).* Check how many bytes a function and its callees can use in a Linux or Windows x86-64 analysis build.

Save this as `entry.fc`. The limit on `entry` includes its call to `answer`.

<!-- doc-test: stack -->
```fastc
@stack(<= 256)
fn answer() -> i32 { return 42; }

@stack(<= 1024)
fn entry() -> i32 { return answer(); }

fn main() -> i32 { return entry(); }
```

```bash
fastc stack entry.fc
fastc stack entry.fc --output-format json
```

On Linux you can also put a limit on `main` to include the C entry wrapper.
On Windows the wrapper calls the CRT and `GetCommandLineW`, whose frame
sizes are unavailable. Expect `bytes: null` for `main` on Windows. Any
limit on that wrapper fails.

Each row gives an inclusive upper bound in bytes or explains why the bound is unknown. JSON keys are function names. Each value contains `bytes` (null if unknown), `limit` (null without a claim) and `reason` (null on success). A bound above the requested limit or an unknown bound for an annotated function fails compilation. Use `fastc stack` or compile the file to check the limit. A syntax and type check alone cannot measure frames.

The analysis adds each frame to the largest callee bound. It counts calls in the emitted assembly, including the C wrapper of `main`. A dynamic frame, unresolved helper, indirect call or cycle without a depth bound makes that path and its callers unknown. A standalone report without limits can succeed with unknown rows. A missing compiler or unreadable report is an error.

## Direct recursion

When termination is proven with `@decreases(n)` on a `u8` parameter,
the deepest chain has at most 256 active calls, including the call at zero.
The analysis reserves all 256 frames even if a caller passes a smaller value.
It also supports `u16` and `u32` with limits of 65,536 and 4,294,967,296
frames. This rule requires a proof without trusted assumptions and a function
without `@requires` or `@implements`. Mutual recursion stays unknown.

## Which build does this cover?

Use GCC or Clang as `cc` on Linux x86-64. On Windows x64, install LLVM `clang` on `PATH` with the MSVC headers and Windows SDK. The Windows profile adds `--target=x86_64-pc-windows-msvc -fverbose-asm` and requires Clang's COFF function markers. It does not cover a build made with `cl.exe`. The analysis compiles the generated C with the bundled runtime and these flags.

```text
-O0 -m64 -mno-red-zone -fno-optimize-sibling-calls -fstack-usage -S
```

Allow eight extra bytes per frame in the calculation for a return address. The bound applies only to this compilation profile. Changing optimization, runtime headers, target, compiler or instrumentation can change the result. In particular, a release executable needs its own evidence. Reserve additional space for callers, process startup, signals and interrupts. The tool never runs your code or measures the space available on a thread.

When a compilation checks a limit, it computes bounds for all emitted functions. The [assumptions ledger](assumptions.md) retains `stack` for each `@panics(never)` function lacking a bound in that run. An earlier standalone report has no effect on later compilations.
