`str::trim`, `str::trim_start` and `str::trim_end` now copy only the
retained bytes into a single allocation. Empty results, including empty
`vec::copy_range` calls, need no allocation. The trimming functions check
their scan and copy bounds at build time.
