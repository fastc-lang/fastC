# Eight-slot map

Run `fastc verify --level V3` in this directory. This prototype for
[#341](https://github.com/fastc-lang/fastC/issues/341) uses inline arrays
and needs fastC's array literals (1.6). No operation allocates.

`insert` scans for a free slot and returns an optional `(index, generation)`
key. `lookup` and `remove` check occupancy and generation in constant time.
After the last positive `i32` generation the slot is retired permanently.
An insertion can therefore fail even when fewer than eight values remain.

Keys belong to one map. They carry no map identity, and fields are public:
do not forge keys, mutate the arrays directly or reuse keys across maps.
V3 checks the generation advance, index and generation bounds and array
accesses. It does not prove the complete map contents after a write
(`MC005` on `remove_at`). Tests exercise stale keys, exhaustion, invalid
indices and capacity. This is a concrete `i32` example for eight entries.
