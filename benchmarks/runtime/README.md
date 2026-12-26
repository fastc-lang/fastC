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
