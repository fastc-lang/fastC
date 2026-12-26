# Prelude V3 proof coverage (#297)

Run with Z3 available:

```sh
FASTC_PRELUDE_REPORT="$PWD/prelude-coverage.md" cargo test --locked -p fastc \
  --test text_codecs prelude_proven_by_build_functions_are_proven_at_v3
```

Linux and macOS CI require a fresh report and publish it in the job
summary. Requesting a report makes a missing solver a test failure.

At `30f1f9a1` on Windows with Z3 4.13.3, the proof suite covered 67
of 565 source bodies (11.86%). The denominator included 522 functions
and 43 implementation methods. The suite checked 86 concrete bodies,
including specializations of 13 generic declarations.

With `str::byte_search`, `starts_with`, `ends_with` and `eq` using
`str::byte_at`, the same suite covered 71/565 bodies (12.57%) and
checked 90 concrete bodies. The proof establishes that the indexes are
in bounds. The search benchmark independently checks returned values.
Adding `find` and `contains_str` brought this to 73/565 (12.92%) and
92 concrete bodies. `find` still has a trusted termination annotation.

With `vec::extend` and 18 saturating arithmetic functions the suite
covered 92/565 (16.28%), including 113 concrete bodies across 14 generic
declarations and the non-generic functions. The `a * b` safety checks
for `mul_sat_u32` and `mul_sat_u64` exhausted the Z3 resource budget
in the prelude replay. Both functions retain runtime checks.

`vec::clone` and `vec::concat` bring coverage to 94/565 (16.64%),
117 concrete bodies and 16 generic declarations. The replay checks
source indexes and arithmetic for `i32` and `Pair`. Destination writes
still depend on the raw memory and allocation assumptions.

With returned container lengths modelled for prelude literals, the replay
also proves `copy_range` and the length postconditions for all three
operations. Coverage reaches 95/565 (16.81%), with 119 concrete bodies
and 17 generic declarations. Changing the range postcondition from
`end - start` to `end` failed replay for both types. Generated C retains
the two range preconditions for callers that cannot prove them.

The checked additions and `vec::from_slice` bring coverage to 98/565
(17.35%), with 123 concrete bodies and 18 generic declarations.
The slice proof checks the source index, counter and returned length
for bytes and `Pair`. The runtime comparison checks the copied bytes.

Replaying vector construction, length, emptiness and clearing plus
`str::make`, `with_cap` and `push_byte` raises coverage to 106/565
(18.76%), with 149 concrete bodies and 23 generic declarations.
`vec::with_capacity` proves an initial length of zero. Its raw writes
and allocation remain trusted.

`str::from_bytes` brings coverage to 107/565 (18.94%), with 150
concrete bodies and 23 generic declarations. The proof of
`result.data.len == b.len` uses the backing vector constructor's
postcondition. Replacing its argument with an empty slice fails replay.
Byte content is checked separately by `benchmarks/runtime/run.py --from-bytes`.

`str::clone_str` and `str::concat_str` also prove their returned lengths
via `vec::clone` and `vec::concat`. Including their `u8` specializations,
the suite covers 109/565 declarations (19.29%) and 154 concrete bodies.
The `--concat` workload checks byte order, allocation and release counts.

After trim, uppercase and split, the Linux suite covered 118/568 bodies.
Adding `vec::release`, `vec::dispose`, `deque::release`, `str::dispose`,
`str::lines` and `str::from_i64` raised the Windows replay to 124/568
(21.83%), with 177 concrete bodies and 26 generic declarations. These
checks cover the wrappers' trap obligations. Correct ownership and the
behavior of the foreign deallocator remain separate requirements.

After bounded string append, coverage reached 133/567. Adding `str::empty`,
`str::byte_count` and deque construction, length, emptiness, indexed read,
front and clear brought Windows replay to 141/567 (24.87%), with 208
concrete bodies and 37 generic declarations. Both `i32` and `Pair` exercise
the new deque operations. `deque::get` still requires a valid index.
The proof relies on `mem::read_at` and the deque representation; it does
not independently establish the contents or validity of the raw buffer.

The denominator counts all parsed fastC function bodies, including private
helpers and implementation methods. Externs and trait signatures have no
fastC body. The numerator counts declarations marked for build-time V3
verification only after the test reaches each one and checks the proof
results and `@panics(never)` claims. Generic definitions count once;
the report separately lists the number of concrete bodies exercised.
An implementation method outside this proof suite remains in the denominator.

This measures which declarations the build verifies. It cannot establish
functional correctness beyond the stated contracts, prove every possible
generic specialization, or validate the C runtime. See the
[trusted base](../../THREAT_MODEL.md).
