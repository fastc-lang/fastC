# RFC: Engine data types and patterns

- Discussion: [#330](https://github.com/fastc-lang/fastC/issues/330), following [RFC 0011 in #241](https://github.com/fastc-lang/fastC/pull/241)
- Status: draft (2.1)

## Summary and motivation

A CSS tokenizer currently sends one record and 33 constants across an engine boundary. A number and an identifier occupy the same record, and a reviewer has to check by hand which fields each tag permits. Let the spec own the type, let the parser construct only legal variants, and let consumers inspect even an owning token without consuming it.

## Reservations for 2.0

- #330 adds no hard keywords, prelude type names or capability names. Keep `match` contextual, reuse `enum`, `struct`, `ref`, `if` and `@repr(C)`. Reserve `ascii "…"` only in patterns and `use spec path::{…}` only as an import form. `ascii` and `spec` remain identifiers.
- Earmark exactly `@private`, `@packed`, `@align` and `@bits` in the annotation namespace. Unknown attributes stay errors until implemented. No ordinary identifiers need migration.
- Freeze default-public user fields, existing layouts, constructor spellings and value binding semantics. Default-private, changing the ABI of `opt` or `res`, or making existing binders borrow implicitly would require a major release. Use the shared arena proposal's `Handle[T]` reservation if adopted. No second handle type here.

## Design

### One kind of sum

```text
enum Tree[T] { Leaf(T), Pair(Handle[Tree[T]], Handle[Tree[T]]) }
enum Token { Ident(Str), Number { value: i32, int_like: bool }, Eof }

let t: Tree[i32] = Tree_Leaf(3);
let n: Token = Token_Number { value: 4, int_like: true };
```

Use struct type parameters and RFC 0011's qualified constructor names. Infer arguments by unifying the expected enum and payload types. Require an explicit result type for unresolved parameters, including phantom parameters on unit variants. Named variants use struct literal rules (all fields exactly once). Reject by-value cycles through any instantiation, including expanding recursion. A handle ends the size walk. It holds an opaque index and identity, grants no access by itself and requires the arena API's live-arena, generation and bounds checks on lookup. Until handles ship, use an index and checked arena access.

The prelude supplies two ordinary enum definitions, schematically

```text
enum opt[T] { some(T), none }
enum res[T, E] { ok(T), err(E) }
```

These are compiler-owned declarations with existing external names. Resolve `opt(T)` and `res(T, E)` to those declarations. Keep all existing constructor forms, contextual inference, inspection helpers, propagation and C representations as adapters keyed by declaration identity. No new aliases enter user scope. Derive coverage, moves, loans and verifier projections from the same variant table as for user enums. Preserve existing special operations on these types only.

### Patterns and results

```text
fn weight(t: ref(opt(Token))) -> i32 {
    return match t {
        some(Token_Number { value, .. }) => value,
        some(Token_Ident(ref name)) if name.data.len > 0 => 1,
        some(Token_Ident(_)) => 0,
        some(Token_Eof()) => 0,
        none => 0,
    };
}
```

A statement retains block arms. In expression position parse `match subject { pattern [if condition] => expression, … }` as a primary expression. Require commas between expressions, permit a final comma and use the statement rule for parenthesising struct literals. Recognise the complete head before committing, preserving calls to functions named `match`. Check every result against one expected type or infer one common type without widening. Only the selected result executes.

Replace each positional binder by a pattern recursively, also in `if let`. A bare payload identifier still binds, even if it spells a unit constructor. Use `Token_Eof()` for a nested user unit test. Top-level unit tests retain their spelling. Named fields accept shorthand or `field: pattern`, with final `..` to ignore remaining fields. Reject duplicate bindings.

Evaluate the subject once. Test arms in order, outer tags before inner tags, then a read-only boolean guard. Guards may use copyable bindings and shared views, with only contract-safe operations. Commit moves only after success. Check coverage by splitting the pattern matrix recursively on constructors. Guards contribute no coverage. Reject an arm already covered by preceding unguarded rows and print a concrete missing pattern on failure. Bound analysis work and diagnose exhaustion without accepting partial coverage.

### Ownership, escape and exclusivity

Apply [RFC 0007](../0007-escape-analysis.md), [0008](../0008-heap-ownership.md) and [0016](../0016-no-alias-mref.md) after substitution across every variant. A value binder copies a copyable payload or moves an owner from owned storage. A move consumes the root on that path. Reject later use if any reaching path consumed it. No move through a reference. Reject mixed moves and borrows of the same root in one arm.

`ref name` borrows the selected place as `ref(T)`, including through a shared subject. Require addressable storage. Keep the root and tag stable during the loan. Carry the original borrow family, reachable loans and storage lifetime through nested bindings and union them at result joins. No escaping references to temporaries or locals. Treat variants as overlapping storage and parameter regions as indivisible. A nested `mref` still counts as writable. Check constructor operands like simultaneous struct fields. Reject conflicting writes, including via a call or deferred use. There is no mutable pattern binder.

### Byte strings

```text
@ensures(result == match host { "localhost" => true, _ => false })
fn local(host: slice(u8)) -> bool {
    return match host { "localhost" => true, _ => false };
}
```

On `slice(u8)`, a literal pattern requires equal length and every byte equal to the corresponding byte of `bytes("…")`, including embedded zero. `ascii "color"` folds A–Z to a–z on both sides and preserves all other bytes. No locale or Unicode folding. The same forms work inside contracts. Require final unguarded `_`. Diagnose shadowed literals, including exact arms swallowed by folded ones. Compile to a length switch then a shared byte decision tree. Keep ordered candidate lists for overlaps and guards, with a linear fallback to bound code size. Never read before the length check.

### Privacy and layout

```text
struct ValidUrl { @private text: Str }
@repr(C) @packed
struct Header { @bits(3) kind: u8, @bits(5) flags: u8, size: u16 }
@repr(C) @align(16)
struct Block { word: u64 }
```

Only the declaring module may name a private field for reading, writing, borrowing or destructuring, or construct a record containing one. Enforce this before generic expansion in the definition's scope, including contracts and safe conversions. Reject bypasses via aggregate initialisation or casts. Whole values may still pass through public APIs. Keep prelude restrictions. Mark every invariant-bearing field private. Privacy alone proves no invariant and cannot protect against foreign writes.

Plain `@repr(C)` retains target C field order and padding. For newly supported payload enums it means a uint32_t ordinal starting at zero followed by a naturally aligned union of per-variant records (omit unit members). Reject foreign-facing payloads without a defined C representation. Require a trusted adapter to validate external tags and active data before constructing safe values. Layout gives no permission to reinterpret arbitrary bytes.

Additional modifiers apply only to C-layout structs in 2.1.

- `@packed` removes padding and sets alignment to one. Initially allow only fixed-width unsigned fields. Emit byte storage with native-endian loads and stores through memcpy into aligned locals. Reject taking field addresses.
- `@align(N)` raises aggregate alignment to a supported power of two, rounding size up accordingly. Reject reduction, combination with packing, unsupported storage including under-aligned allocation, and overflow in size calculations.
- `@bits(W)` groups consecutive unsigned fields of identical fixed-width type into storage units of that type, low bits first. Start a new unit when the next field would cross the boundary. Require literal widths from one through the unit width. Zero unused bits on construction. Use unsigned masks and read-modify-write, special-casing full width. No field references or native C bit fields. Siblings share one place for alias checks. These rules specify native byte order. Wire protocols still specify endianness explicitly.

### Types owned by specs

Allow the same public-field struct and enum declarations in `.fcs`, using only spec-visible types. Import into code with `use spec tokens::{Token}` followed by a semicolon, bringing its constructors too. Use the [spec module rules](draft-reusable-specs.md) for imports between specs. Identity is package, module and declaration, plus type arguments. Reject structural lookalikes at `@implements`. Emit one shared definition per instantiation. Lock field order, types, variants and layout annotations and propagate edits to every dependent approval. Keep private constructors in source modules until specs have a way to designate a trusted implementing module.

## Verification and C lowering

VIR represents each sum as a bounded tag and typed payload slots per constructor. Constructors constrain only the active slots. SMT uses bitvectors for tags and integers, including target-width checks for both usize widths. Project only under the corresponding tag condition. Lower arms to ordered path conditions including previous failures and guard definedness, then join results with conditional terms. Contracts inspect payloads by pure, non-consuming matches. Forget facts on possibly overlapping writes. Model a byte literal test as length equality and guarded byte selects, with unsigned ASCII folding. Never assume unknown memory contents or distinct handle validity.

Generate a fit obligation on every bit-field initialiser and write, before narrowing. For three bits prove the source is in 0..7 inclusive. Reads zero-extend extracted bits. Model updates as masked replacement preserving neighbours. Invalid constant widths are type errors. At V1 check fits and contracts at runtime. V2 removes only proven checks. Unsupported memory, solver limits and unknowns retain checks and reasons, and fail strict V3. Exhaustiveness and privacy are static at every level. Proofs cover logical values, not C ABI correctness or unsafe producers.

Monomorphise once per concrete type. Use existing layout adapters or tagged C11 unions, sequenced temporaries, switches and branches assigning a result local. Borrow the original storage, never a copied union. Emit constants as byte arrays with explicit lengths. Use C11 aligned first members or MSVC alignment declarations and assert size, alignment and storage offsets against the target layout with compile-time checks on GCC, Clang and MSVC. Reject mismatches. Include instantiation, target and layout in cache keys.

## Compatibility, cost and alternatives

Under [VERSIONING.md](../../../VERSIONING.md) all additions occupy previously rejected forms. Default-private would invalidate cross-module field reads and literals. A 2.0 migration would have to mark existing fields public before that switch. Opt-in privacy avoids that churn. Parallel tag constants lose coverage checking. Native C bit fields leave ordering to the compiler. Monomorphisation and decision trees cost code space, but need no allocator or runtime registry, consistent with [DIRECTION.md](../../../DIRECTION.md).

## Staging and acceptance tests

1. Snapshot old source, diagnostics and ABI fixtures. Add generic declarations and prelude adapters. Round-trip nested results and reject infinite trees while accepting handle recursion.
2. Add pattern checking, VIR and C together. Prove a nested leaf projection, falsify it with a changed constructor, test guard fallthrough and one evaluation. Reject a dangling arm result and an overlapping mutable call. Emit stable JSON codes, primary and related spans, missing patterns and a suggested `ref name` for a borrowed move.
3. Compare a 98-arm byte dispatch against sequential tests on empty, truncated, mixed-case, NUL and high-byte inputs. Force solver timeout and check V2 traps and V3 rejection.
4. Add privacy, spec identity and layout. Reject external literals and stale locks. Compare C harness offsets and byte vectors at debug and optimised settings across all three compilers. Exhaust three-bit stores including 8, check adjacent flags survive and reject packed loans.
