# Runtime appends (#528)

```sh
python3 -B benchmarks/runtime/run.py --fastc target/release/fastc --cc clang
```

Add `--baseline /path/to/previous/fastc` to compare two generated preludes.
Both use this checkout's runtime header and the same Clang or GCC at `-O3`.
The driver calls `str::push_bytes` with dynamic slices. The reference uses
a capacity check and `memcpy` on the same preallocated string. Both use
a non-inlined call per append.

Each sample appends 8 MiB in equal chunks. One warm-up precedes 21 timed
samples per size. Report median, nearest-rank p95 and median throughput.
The clock excludes compilation, setup and byte-for-byte validation.
The custom allocator checks one 8 MiB allocation and zero resizes per
size across all samples. This measures the largest allocation request.
Process RSS is unmeasured. Executable size includes the driver and runtime.
Before timing, the generated implementation must preserve the prefix and
copy every input length from 0 through 4096, including embedded zeros
and growth from a one-byte allocation.

## Windows x64, Clang 23.1.7

Two local runs against `e3d4472e`. Times are median milliseconds per
8 MiB, in run order. Both generated executables were 151,040 bytes.

| Chunk bytes | Previous | Single length update | C reference |
|---:|---:|---:|---:|
| 8 | 9.949 / 8.251 | 5.621 / 4.656 | 4.638 / 3.890 |
| 64 | 6.848 / 5.467 | 0.845 / 0.671 | 0.895 / 0.749 |
| 512 | 10.362 / 5.036 | 0.789 / 0.395 | 0.603 / 0.318 |
| 4096 | 9.553 / 5.016 | 0.660 / 0.368 | 0.678 / 0.382 |

Host load varied across runs. CI checks output and allocation counts;
timing remains informational. The V3 prelude test checks arithmetic and
input indexing. Destination writes still rely on `vec::reserve` providing
room and the trusted raw-memory helper `mem::write_at`.

## Whole programs

```sh
python3 -B benchmarks/runtime/programs.py --baseline /path/to/previous/fastc --fastc target/release/fastc
```

With Z3 available, compile both workloads at V3 and build their C at
`-O3`. The runner alternates execution order, discards one warm-up per
binary and reports 21 wall-time samples as median and p95, including
process startup and pipe I/O. `--lines-only` skips the frontend.

The line workload checks all 4,195,328 output bytes against a separately
constructed buffer, including embedded zeros. On Windows x64 with Clang
23.1.7, switching `write_line` from individual byte writes to the counted
stdout writer reduced the median from 151.321 to 32.671 ms and p95 from
165.002 to 38.783 ms. Both compilers already included the append change.

The frontend tokenizes, parses and pretty-prints `selfhost/src/parser.fc`.
Each mode must match the baseline byte for byte. With the append change
alone, Windows median times moved from 14.759 to 14.333 ms for tokens,
17.174 to 17.274 ms for syntax, and 16.228 to 16.372 ms for pretty output.
These measurements show no consistent end-to-end frontend improvement.
