### Added
- Allocation failure (#295, RFC 0019). Fallible prelude APIs return
  `res(_, AllocError)` (`AllocError_OutOfMemory`, `AllocError_CapacityOverflow`)
  instead of trapping: `vec::try_with_capacity`, `vec::try_reserve`,
  `vec::try_push`, `str::try_with_cap`, `str::try_push_byte`,
  `str::try_push_str`, `str::try_push_bytes`, `hashmap::try_insert`; on `err`
  the container is unchanged. `vec::push_within` and `str::push_byte_within`
  push into a pre-sized container and never allocate (`@requires(len <
  cap)`, proven or checked on entry). New function claims `@alloc(none)` (no
  allocation reachable through the call graph, prelude included, and no call
  through a function pointer) and `@alloc(bounded)` (only pre-sized
  containers, created outside loops and recursion; nothing grows), checked
  at every level. The assumptions ledger lists every user function that
  calls an allocating prelude function that traps when memory runs out
  (kind `allocation`). Reported in `fastc prove` (text and JSON `alloc`),
  the verdict (`alloc_blocking`), `fastc review` and the LSP hover. The
  runtime has a failing-allocator hook for tests (`-DFASTC_ALLOC_FAIL_HOOK`,
  `FASTC_ALLOC_FAIL_AFTER=N`).

### Documentation
- RFC 0019; the annotations page; THREAT_MODEL.md; the skill's contracts
  reference.
