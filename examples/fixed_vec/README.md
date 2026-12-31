# Fixed-capacity vector

This standalone example explores the fixed vector in [#341](https://github.com/fastc-lang/fastC/issues/341).
`FixedVec4` stores four `i32` slots inline in an `arr(i32, 4)`. The element
type and capacity are concrete. All operations carry `@noalloc`.

From the repository root, with `fastc`, a solver and a C compiler on `PATH`:

```sh
cd examples/fixed_vec
fastc verify --level V3
```

Start with `empty_vec()`. Pass `addr(v)` to `length`, `is_empty`, `is_full`
and `get`, and `addrm(v)` to `push` and `pop`. See [the implementation and
tests](src/main.fc) for complete calls.

- `get` uses zero-based indexing and returns `none` outside the live prefix.
- `push` appends one value. At capacity it returns `false` without writing.
- `pop` returns the last value or `none` when empty. It shortens the live
  prefix without clearing the slot.

The fields are public. Use the operations to maintain the count. A count
above four is treated as empty; the next push starts at slot zero and a pop
resets the count to zero. A direct write of an in-range count can expose
stale slots.

## Proof scope

V3 proves the length and empty/full predicates, when `get` returns `some`,
and the array bounds and arithmetic checks. After `push`, the count is at
most four; failure implies full and success implies nonempty. After `pop`,
the count is below four and `none` implies empty.

The postconditions describe the count on return. The tests check exact
count changes, element values and order, preservation on a rejected push,
slot reuse and recovery from an invalid count. These are runtime examples,
not universal proofs of the sequence contents.
