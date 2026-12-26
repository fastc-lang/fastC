# Runtime appends (#528)

```sh
python3 -B benchmarks/runtime/run.py --fastc target/release/fastc --cc clang
```

Add `--baseline /path/to/previous/fastc` to compare two generated preludes.
Both use this checkout's runtime header and the same Clang or GCC at `-O3`.
The driver calls `str::push_bytes` with dynamic slices. The reference uses
a capacity check and `memcpy` on the same preallocated string. Both use
a non-inlined call per append.

`--padded` appends fields with 25% trailing fill bytes. The C reference
uses `memcpy` and `memset`. Before timing, the generated function also
appends a string to itself for lengths 0 through 4096, with both alignments
and widths below and above the source length. On Windows x64 with Clang,
8 MiB in 4096-byte fields took 11.679 ms median at `1e5eba1d`, 0.462 ms
with direct writes and 0.625 ms in C. For 8-byte fields the corresponding
times were 24.513, 11.990 and 6.053 ms. These are single-host measurements.

`--decimal` measures `str::push_u64`. Before timing, it checks 10,061
inputs against `snprintf`, including both sides of each power of ten
and `UINT64_MAX`. A one-byte NUL prefix forces growth. Each candidate
append must resize once and release the buffer on disposal. Timed runs
check every field in a preallocated 8 MiB buffer (whole fields only).
The C reference extracts digits with division by ten into a local array,
then copies them to the output.

Windows x64 Clang `-O3`, median milliseconds over 21 samples:

| Digits | `2974c75e` | Direct writes | C reference |
|---:|---:|---:|---:|
| 4 | 28.804 | 19.753 | 24.155 |
| 8 | 23.271 | 14.997 | 16.913 |
| 16 | 16.699 | 13.466 | 14.730 |
| 20 | 20.025 | 12.142 | 14.853 |

`--hex` measures `str::push_hex_u64` with an eight-digit number and
minimum widths of 8, 64, 512 and 4096. Before timing, `snprintf` checks
1,950 number/width combinations including zero, powers of two, mixed
digits, the maximum `u64` and widths shorter than the digits. The generated code
starts with a one-byte buffer holding a NUL, so each case forces growth.
The timed runs use a preallocated 8 MiB output and check every field.
Both checks require exactly one release for each output buffer.

Windows x64, Clang `-O3`, median milliseconds for 8 MiB:

| Width | `3b38937c` | Direct writes | C reference |
|---:|---:|---:|---:|
| 8 | 39.743 | 13.677 | 11.034 |
| 64 | 16.057 | 1.943 | 1.590 |
| 512 | 12.838 | 0.433 | 0.380 |
| 4096 | 7.881 | 0.405 | 0.351 |

Each timed variant allocated once and never resized. Large widths
primarily measure zero filling. Timings are informational.

Use `--trim` to measure `str::trim` against a C whitespace scan and
`memcpy`. Each timed input has a leading tab, a binary payload ending in
NUL and a trailing CR. Sizes and throughput count retained bytes. The
driver checks the bytes, one allocation per nonempty result, zero resizes,
and matching releases. `peak_bytes` is the largest single allocation.
For 8 MiB of 4096-byte payloads on Windows x64 with Clang, the median
fell from 23.507 ms at `468eb3a0` to 1.003 ms (C: 0.517 ms). Allocations
fell from 4096 to 2048 and resizes from 43008 to zero. The generated
benchmark executable grew by 2048 bytes. Timings are informational.

`--upper` measures `str::to_upper` against an optimized ASCII conversion
loop in C. The input cycles through all 256 byte values. Before timing,
the driver compares every prefix length from 0 through 4096 against a
separate byte table and checks ownership and allocation counts. On
Windows x64 with Clang, processing 8 MiB in 4096-byte strings took
14.391 ms median at `85e9133c`, 1.376 ms with packed output, and 1.511 ms
in C. The packed version removed all 20,480 resizes. Both fastC builds
allocated 2048 output buffers, one for each string.

`split.c` checks the generated `str::split` against `memchr` for all
inputs of length zero through seven over NUL, comma, `a` and byte 255,
with each byte as the delimiter. Two 4096-byte inputs exercise a long
field and repeated empty fields. The driver requires a single allocation
per nonempty field, no field resizes, and balanced releases.

```sh
work=$(mktemp -d)
target/release/fastc compile --level V3 examples/str_split_demo.fc -o "$work/generated.c"
cc -O3 -I runtime -I "$work" benchmarks/runtime/split.c -o "$work/check-split"
"$work/check-split"
```

Use `--extend` for `vec::extend` with byte vectors. This uses the same
growth cases, counters and reference. On Windows x64 with Clang 23.1.7,
an 8 MiB append in 4096-byte chunks took 6.458 ms median at `3b0e96a7`
and 0.389 ms with a single length update. At eight bytes per call the
medians were 11.116 and 6.585 ms. The executable grew by 512 bytes.
Timings vary with host load; the byte and allocation checks are required.

[Linux run 51959926842](https://github.com/fastc-lang/fastC/actions/runs/51959926842)
compared extension at `e3d4472e` and through `173508cc`. With 4096-byte
chunks GCC went from 6.708 to 0.336 ms (C reference 0.338 ms) and Clang
from 6.661 to 0.347 ms (C reference 0.343 ms). In the same run, Clang
frontend medians changed by less than 2% in each mode.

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

## Linux x64

[Ubuntu run 51957190180](https://github.com/fastc-lang/fastC/actions/runs/51957190180)
compared `27a62c48` with its parent. Median milliseconds per 8 MiB:

| Compiler | Chunk bytes | Previous | Single length update | C reference |
|---|---:|---:|---:|---:|
| GCC | 8 | 12.488 | 5.906 | 5.567 |
| GCC | 64 | 11.647 | 0.684 | 0.628 |
| GCC | 512 | 11.212 | 0.206 | 0.219 |
| GCC | 4096 | 11.194 | 0.168 | 0.158 |
| Clang | 8 | 12.248 | 4.911 | 5.238 |
| Clang | 64 | 11.356 | 0.621 | 0.581 |
| Clang | 512 | 11.185 | 0.190 | 0.185 |
| Clang | 4096 | 11.161 | 0.178 | 0.151 |

The GCC executable grew from 17,136 to 17,152 bytes. Both Clang
executables were 17,024 bytes. The repeated input and destination can
stay in cache; these rates do not measure sustained main-memory bandwidth.

## Whole programs

```sh
python3 -B benchmarks/runtime/programs.py --baseline /path/to/previous/fastc --fastc target/release/fastc
```

With Z3 available, compile the workloads at V3 and build their C at
`-O3`. The runner alternates execution order, discards one warm-up per
binary and reports 21 wall-time samples as median and p95, including
process startup and pipe I/O. `--lines-only` selects line output.
`--repeat-only` builds and prints one 4 MiB string from a 16-byte
seed containing a zero byte. The entire output must match the Python
reference. On Windows x64 Clang, reserving once and using `push_str`
reduced the median from 27.792 to 24.239 ms and the measured peak
working set from 8.42 to 7.39 MiB. This includes writing to the pipe.

Each variant also reports executable bytes and one separate, untimed
run's peak resident memory in MiB. This run reads the same input from a
temporary file and must reproduce every output byte. Windows measures
peak working set using the original child handle. On Linux install GNU
`time` at `/usr/bin/time` (Ubuntu package `time`). It runs the program
from a small parent so Python's retained output buffers cannot set the
child's peak RSS. Other Unix platforms use `wait4` directly and may
include memory inherited at startup. Unavailable counters appear as `n/a`. Compare these
values only within one platform and launcher configuration.

Windows x64 Clang `-O3`, `e3d4472e` to `0b889e0f`: the line workload
peaked at 3.86 and 3.85 MiB respectively. The frontend executable shrank
from 358,912 to 354,816 bytes. Peak MiB for tokens, syntax and pretty
were 5.30/6.53/6.15 before and 5.29/6.52/6.11 after. These single samples
do not establish a memory improvement.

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

## Copying a slice into a new vector

Run `run.py --from-slice --fastc PATH --baseline PREVIOUS`. Each sample
copies 8 MiB in independent vectors, including allocation, comparison
and release in all three timings. The C reference uses the same allocator
and `memcpy`. The driver checks lengths 0 through 4096 before timing,
including embedded zeros. Empty inputs allocate nothing; each nonempty
copy requires one exact allocation, no resizes and one release.

Use `--from-bytes` instead of `--from-slice` to measure `str::from_bytes`
under the same checks. The driver transfers ownership of the returned
string's backing vector and releases it after the comparison.

`--concat` splits each binary input at one third of its length, joins
the two parts with `str::concat_str` and compares against two `memcpy`
calls. Empty output needs no allocation. Nonempty output must be packed
in one allocation without resizes. The previous runtime is allowed to
grow its buffer; the table reports resize counts across 8 MiB per sample.
`peak_bytes` is the largest single output allocation, excluding inputs.

On Windows x64 with Clang `-O3`, 2,048 joins producing 4,096 bytes
each went from 20,480 resizes at `e3d4472e` to zero. Two runs measured
7.231 and 9.957 ms baseline medians, 0.503 and 0.477 ms with packed
copies and 1.106 and 0.628 ms for C. Timing is informational.

[Linux replay through #570](https://github.com/fastc-lang/fastC/actions/runs/51975313114)
also removed all 20,480 resizes. The 4,096-byte baseline, packed and C
medians were 2.593, 0.150 and 0.151 ms with GCC and 4.630, 0.160 and
0.161 ms with Clang. The packed p95 was 0.158 ms with GCC and 0.166 ms
with Clang. These repeated small copies can stay in cache.

On Windows with Clang `-O3`, 4096-byte chunks took 0.617 ms median
with the seed-and-push implementation, 0.461 ms with a single copy
and 0.448 ms in the C reference. At 64 bytes the corresponding medians
were 7.468, 6.866 and 6.698 ms. Timing remains informational.

On [Ubuntu through #550](https://github.com/fastc-lang/fastC/actions/runs/51966813852),
the same 4096-byte workload took 0.998, 0.167 and 0.169 ms with GCC.
Clang already optimized the previous version: 0.166, 0.165 and
0.167 ms respectively. Both passed the byte and allocation checks.

## CSS input preprocessing

```sh
python3 -B benchmarks/runtime/css.py --fastc target/release/fastc --cc clang \
  --baseline /path/to/previous/fastc --css-dir ../rbrowse/tests/fixtures/sites
```

Both optional arguments can be omitted. The driver snapshots local `*.css`
files in filename order with LF separators and checks for valid UTF-8.
The timed operation handles the CSS Syntax input preprocessing rules for
CRLF, CR, form feed and NUL. It copies other UTF-8 bytes unchanged. Decoding
malformed input, tokenization and rendering are outside this measurement.

Both compilers build `css.fc` at V3. The C comparison uses `memcpy` for
ordinary runs. Each run reserves the expected output size before timing,
then checks all bytes against Python replacements and releases the string.
The driver requires one allocation for nonempty output, no resize and a
matching release. Peak bytes count the output buffer alone. One warmup
precedes 21 samples; file reads and validation are outside the timer.
CI runs synthetic clean and mixed inputs plus six boundary cases.

On Windows x64 with Clang `-O3`, 37 local rbrowse fixtures (4,220,112
input bytes) took 5.712 ms median at `e3d4472e`, 1.994 ms through
`43b639c8` and 3.284 ms in C. Respective p95 times were 7.855, 2.087
and 3.436 ms. Each allocated 4,219,904 output bytes once. On mixed
synthetic input the candidate took 2.813 ms and C took 2.660 ms.
On a second run with the same local corpus the medians were 8.824,
3.462 and 3.565 ms. Timings are informational and depend on the
corpus and machine load.

[Linux replay through #568](https://github.com/fastc-lang/fastC/actions/runs/51974267919)
used synthetic inputs with one allocation per run. Median milliseconds:

| Compiler | Input | Baseline | Candidate | C |
|---|---|---:|---:|---:|
| GCC | Clean | 1.859 | 0.984 | 0.824 |
| GCC | Mixed | 2.050 | 1.414 | 1.830 |
| Clang | Clean | 2.776 | 0.752 | 0.744 |
| Clang | Mixed | 1.961 | 1.110 | 1.187 |

## Substring search

```sh
python3 -B benchmarks/runtime/search.py --fastc target/release/fastc --cc clang
```

The driver compares `str::find` against the first matching `memcmp`
window for 129,921 pairs of binary strings (haystacks through nine bytes
and needles through six), plus longer cases where both endpoints match
and the interior differs. It checks the empty needle, overlaps, embedded
zeros, longer needles and the last possible start. Each pair also checks
prefix, suffix and equality against the corresponding `memcmp` windows.
Single-byte needles additionally exercise `str::byte_search` directly.

Pass `--css-dir ../rbrowse/tests/fixtures/sites` to scan a snapshot of
local stylesheets for `/*`, `*/`, `url(`, `@media` and `background-color`.
The driver compares every non-overlapping match offset with Python
`bytes.find` before checking the count and sum of offsets on each timed run.
The timed region
includes iterating over hits and excludes loading the files. These
are byte searches, without CSS tokenization or case folding.

Add `--baseline /path/to/previous/fastc` for a comparison. The timed
workload searches a 1 MiB buffer filled with `a` for a match near the
end. The needle starts with either `b` or a shared prefix of `a` bytes
and ends in `z`. The shared-ends case moves the `z` to the penultimate byte
so both endpoints match throughout the scan. The frequent-end case
alternates `a` and `z` and searches for a suffix `bz`, exercising dense
false candidates. One-byte needles are identical in all four cases.
The C comparison uses `memchr` to locate
the final byte and remembers the last mismatch. Each row reports the
median and nearest-rank p95 over 21 searches after warm-up, median
throughput through the end of the first match, and the size of the
whole test executable. `peak_MiB` measures process peak RSS (Windows:
peak working set; Linux requires GNU `/usr/bin/time`). Synthetic cases share one process including the binary
oracle; each stylesheet pattern runs in its own process, including the
loaded stylesheet buffer. The driver aborts on any fastC allocator call
(allocation, resize or release); its own input storage is separate.
Remembering a mismatch helps on repeated input, but
varying mismatch positions can still produce quadratic work.
