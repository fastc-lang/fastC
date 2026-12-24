# Spec files

*Since 1.4. Design: [RFC 0002](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0002-spec-files.md), issues #24 and #62.*

A proof shows that code does what its contract says. It cannot show that the contract says what you meant. So the contract is the part a person has to read and own, and it should not be something the author of the code can quietly change.

Spec files put the specification in one place, apart from the code:

- `specs/*.fcs` hold `spec fn` declarations: a signature and its `@requires` / `@ensures`, with no body. They cannot import anything, so a spec never depends on the code that implements it.
- A function in `src/` implements a spec with `@implements(module::name)`. The compiler checks the signature and adds the spec's contracts to the function's own; then they are proven, or checked at runtime, like any contract.
- Any number of functions may implement the same spec.
- `specs.lock` records the version of each spec that a person approved. `fastc build` fails when a spec changed without approval, and only `fastc spec approve`, run by a person, updates the lock.
- Since 1.5, `fastc build` also fails when a spec has no implementation ([#213](https://github.com/fastc-lang/fastC/issues/213)), and when the gate's own settings in `fastc.toml` changed without approval ([#214](https://github.com/fastc-lang/fastC/issues/214)).

## A worked example

```text
myproject/
├── fastc.toml
├── specs/
│   └── math.fcs
├── specs.lock
└── src/
    └── main.fc
```

`specs/math.fcs`:

<!-- doc-test: spec "math" -->
```text
/// `x` limited to the range `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
```

The spec's module is its path under `specs/` without `.fcs`: here `math`, so the spec is `math::clamp`. In `specs/net/port.fcs` it would be `net::port`.

`src/main.fc`, with two implementations:

<!-- doc-test: project -->
```fastc
@implements(math::clamp)
fn clamp_a(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

@implements(math::clamp)
fn clamp_b(x: i32, lo: i32, hi: i32) -> i32 {
    if (x > hi) {
        return hi;
    }
    if (x < lo) {
        return lo;
    }
    return x;
}

fn main() -> i32 {
    return (clamp_a(5, 0, 10) - clamp_b(5, 0, 10));
}
```

Neither function repeats the contract: after binding, both have `@requires(lo <= hi)` and `@ensures((result >= lo) && (result <= hi))`. `fastc prove` lists the obligations under each implementation; a diagnostic about a clause that came from the spec (a type error in it, say) names `specs/math.fcs`.

`fastc spec check` checks the whole picture:

```text
$ fastc spec check
# Spec check

1 spec, package level V2, implementations found from `src/main.fc`. Result: **pass**.

## Specs

### `math::clamp` (specs/math.fcs)

...

- `clamp_a` at V2: **proven**
- `clamp_b` at V2: **proven**

## Approval (specs.lock)

Every spec item is approved in `specs.lock`.
```

Each implementation is `proven` (every `@ensures` proven), `runtime` (some checked at runtime, which V0 to V2 allow) or `failing` (an `@ensures` disproved, or not proven at V3). `fastc new --specs` creates a project with this layout.

## What a spec file may contain

- **`spec fn name(params) -> T;`** with `@requires`, `@ensures`, `@example`, `@panics(never)` and `@verify(V0..V3)` before it. `spec` is a keyword only here, in front of `fn`. Other annotations, generics and a body are errors.
- **Type aliases**, plain or refined: `type Pos = i32 where self > 0;`.
- **Opaque types** (since 1.6): `type Store;`, a type the implementation defines in `src/` (see below).
- **Constants** and **predicates** (since 1.6 (unreleased), RFC 0023): `const MAX_CP: u32 = 0x10FFFF;`, `pred scalar(cp: u32) = ...;`. See [Constants and predicates](#constants-and-predicates).
- Doc comments and comments.

Nothing else: no `use`, `mod`, `struct`, functions with bodies or `pub`. A spec's types are primitives, pointers, slices, arrays, `opt` / `res` and function types built from them, the prelude's `Vec[T]` and `Str` (since 1.6), and the aliases and opaque types declared in the same file. Naming a type from `src/` is an error.

`fastc fmt specs/math.fcs` formats a spec file.

### Refined types in a spec

<!-- doc-test: spec "math" -->
```text
type Pos = i32 where self > 0;

@ensures(result >= x)
spec fn grow(x: Pos) -> Pos;
```

A refined alias used as a whole parameter or return type is part of the contract: on a parameter it becomes a `@requires` (`x > 0`), on the return type an `@ensures` (`result > 0`). The implementation writes the base type:

<!-- doc-test: project -->
```fastc
@implements(math::grow)
fn grow(x: i32) -> i32 {
    if (x < 1000) {
        return (x + 1);
    }
    return x;
}
```

A refined alias inside another type (`ref(Pos)`, `slice(Pos)`) is an error in a spec.

### Vectors, strings and opaque types

*Since 1.6* ([RFC 0017](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0017-specs-over-runtime-data.md), [#270](https://github.com/fastc-lang/fastC/issues/270)). A spec can describe the functions a module is made of, not only its arithmetic: it may name `Vec[T]` and `Str`, read their length (`v.len`, `s.len`) and, for integer elements, their elements (`at(v, i)`, `at(s, i)`) in its clauses, quantify over them (`forall(k in 0..s.len, ...)`), and declare an **opaque type** for the state an implementation keeps:

<!-- doc-test: spec "text" -->
```text
/// A table, defined by the implementation.
type Store;

/// Does `line` start with `GET `?
@ensures(result == ((line.len >= 4) && ((at(line, 0) == 71) && ((at(line, 1) == 69) && ((at(line, 2) == 84) && (at(line, 3) == 32))))))
spec fn is_get(line: ref(Str)) -> bool;

/// Store `value` under `key`, a key of 1 to 64 bytes.
@requires((key.len > 0) && (key.len <= 64))
spec fn store_set(s: mref(Store), key: ref(Str), value: ref(Str)) -> bool;
```

Each implementation binds `Store` to a struct of its own at the same position, and every implementation of every spec in the file must bind it to the same struct (`binds the opaque type text::Store to A, but ... binds it to B` otherwise). A spec can't read an opaque type's fields: they are the implementation's.

<!-- doc-test: project -->
```fastc
@implements(text::is_get)
fn is_get(line: ref(Str)) -> bool {
    if (line.len < 4) {
        return false;
    }
    if (str::byte_at(line, 0) != 71) {
        return false;
    }
    if (str::byte_at(line, 1) != 69) {
        return false;
    }
    if (str::byte_at(line, 2) != 84) {
        return false;
    }
    return str::byte_at(line, 3) == 32;
}

struct Table {
    count: u32,
}

@implements(text::store_set)
fn store_set(s: mref(Table), key: ref(Str), value: ref(Str)) -> bool {
    discard(key);
    discard(value);
    if (deref(s).count >= 64) {
        return false;
    }
    deref(s).count = deref(s).count + 1;
    return true;
}
```

`is_get` is proven at V3: the verifier models a `ref(Str)` or `ref(Vec[T])` parameter's length and elements (see [Contracts](contracts.md#vectors-and-strings-in-contracts)). For a spec over `slice(u8)`, a caller passes a vector's bytes with `str::as_bytes(addrm(line))` / `vec::as_bytes(addrm(v))` (see [Arrays and slices](arrays-slices.md#slice-views-of-vectors-and-strings)).

### Constants and predicates

*Since 1.6 (unreleased), [#324](https://github.com/fastc-lang/fastC/issues/324).* A spec file can name a value or a condition once and use it in every clause:

<!-- doc-test: spec "text" -->
```text
/// The largest code point.
const MAX_CP: u32 = 0x10FFFF;

/// A Unicode scalar value: not a surrogate.
pred scalar(cp: u32) = (cp <= MAX_CP) && !in(cp, 0xD800, 0xDFFF);
pred in(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);

@requires(scalar(cp))
@ensures(scalar(result))
spec fn keep(cp: u32) -> u32;
```

A constant has an integer or `bool` type and a value fastC computes from literals and the file's other constants. A predicate is a `bool` expression over its parameters, the file's constants and predicates, with quantifiers allowed; it can't reach itself, and its parameters can't be refined types. The file is type-checked as a whole first, so a predicate's arguments have its parameters' types.

Both are expanded where a spec uses them: a constant becomes `cast(T, value)`, a predicate call its expression with the arguments in place of the parameters (its quantifier variables renamed apart). The implementation's contract is therefore the expanded clause; nothing from the spec file becomes a function in `src/`.

Constants and predicates are spec items: `specs.lock` approves them (kinds `const` and `pred`), and `fastc spec list` lists them. A change to one is weighed by the specs it changes: if any spec fn of the file is weaker with the new definition (an `@ensures` no longer implied, a `@requires` tightened), the item is `weakened`; otherwise `changed`.

### Requiring proofs

`@verify(V3)` on a spec fn raises every implementation to at least V3: each one's `@ensures` must be proven, or the build fails.

### Examples and `@panics(never)` in a spec

*Since 1.5.* A spec can state input/output pairs its contract must pin down, and require every implementation to be `@panics(never)`: proven so that no input meeting the `@requires` can make it trap (assuming allocation succeeds, the stack does not overflow and `extern` code does not trap):

```text
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@ensures((x < lo) || ((x > hi) || (result == x)))
@ensures((x >= lo) || (result == lo))
@ensures((x <= hi) || (result == hi))
@example(clamp(5, 0, 3) == 3)
@example(clamp(-1, 0, 3) == 0)
@panics(never)
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
```

- `fastc spec check` checks each example against the spec's own contract (no implementation needed) and lists it as `entailed`, `underdetermined` (with an `alternative` result the contract also allows), `contradicted`, `violates_requires`, `malformed` or `unknown`; see [Contracts](contracts.md#spec-examples-example). Any status but `entailed` and `unknown` fails the check. In JSON each spec has an `examples` array.
- Every implementation inherits the spec's examples and its `@panics(never)`, so `fastc build` and `fastc prove` check them on the implementation too. An implementation with a different `@panics` annotation is an error.
- `fastc spec check --run-examples` also compiles the entry file with a generated `main` that calls each implementation on each example's arguments, runs it, and fails if one returns another value or traps (JSON: `example_runs`, each with `outcome` `pass`, `fail` or `trap`). This catches a body at V1 or V2 whose proofs are incomplete. It needs a C compiler and builds in `build/examples/`. [`fastc test`](../cli/test.md) (since 1.5) runs the same examples, each as its own test (`example: f(args) == value`) in its own process.
- *Since 1.6* ([#268](https://github.com/fastc-lang/fastC/issues/268)). While an implementation is unfinished (in parallel development, a module another agent has not delivered), mark it [`@stub`](annotations.md#stub): its inherited `@panics(never)` is deferred instead of failing every build, test and proof of the program, so the other modules can be built and tested below V3. Its runtime checks stay in, `fastc spec check` lists it as `stub`, and a build at V3 or a release build fails until it is implemented and the mark removed.
- Examples and `@panics(never)` are part of the approved spec text. Removing or editing an example is a weakening (`example-removed`), and so is dropping `@panics(never)` (`panics-removed`): both need a new approval.

## Rules for implementations

An implementation:

- is a free function (in the entry file or any module; not an impl method) and not generic;
- has the spec's parameters, with the same names and types in the same order, and the same return type (spec aliases written as their base types); its own name can be anything;
- may add `@ensures`: a stronger promise is always fine;
- may keep a `@requires` only if it is one of the spec's own clauses (or, with Z3, follows from them). An implementation must accept every input the spec accepts.

The spec's clauses come first in the merged contract; duplicates are dropped.

## Errors

An unknown spec:

```text
  × Resolution error: unknown spec `math::clmp`
   ╭─[src/main.fc:1:1]
 1 │ @implements(math::clmp)
   · ───────────┬───────────
   ·            ╰── here
```

A signature mismatch:

```text
  × Type error: `clamp_a` does not match the signature of spec `math::clamp`:
  │ parameter `x` has type `i64`, the spec `i32`
  help: the spec in specs/math.fcs is `fn clamp(x: i32, lo: i32, hi: i32) ->
        i32`; an implementation takes the same parameters (names and types,
        with the spec's types written as their base types) and returns the
        same type
```

A stronger precondition than the spec's:

```text
  × Verification error: `clamp_b` strengthens the precondition of spec
  │ `math::clamp`: `@requires(x > 0)` ...
  help: an implementation must accept every input its spec accepts. Remove
        this @requires, or ask the spec's owner to change the spec in specs/
        math.fcs
```

A spec that imports, or names a type it does not declare:

```text
  × specs/math.fcs:5: Parse error: spec files cannot import
  × specs/math.fcs:5: Resolution error: in spec `math::f`: parameter `p`:
  │ `Point` is not a type declared in this spec file
```

## Approving spec changes

Every spec item (each `spec fn` and `type`) has an approved version in `specs.lock`, next to `fastc.toml`. `fastc build`, `fastc run` and `fastc spec check` compare the specs with it. An item is `approved`, `new`, `changed` (but no weaker), `weakened` (an `@ensures` dropped or loosened, a `@requires` tightened, a refinement widened, an `@example` removed or edited, `@panics(never)` dropped), `removed`, `unlocked` (there is no `specs.lock`), or, since 1.5, `unattested` (the project lists approvers and the approval is not signed by one of them). By default anything but `approved` fails the build; `[specs]` in `fastc.toml` can turn either class into a warning.

Since 1.5, every `spec fn` must also have an implementation: removing the last `@implements(module::name)` of a spec (or never writing one) unbinds it, so nothing has to meet it, and `fastc build` and `fastc run` fail at every level, as `fastc spec check` does ([#213](https://github.com/fastc-lang/fastC/issues/213)). For spec-first work, where a spec is approved before it is implemented, `[specs] unimplemented = "warn"` makes it a warning.

The settings that decide what the gate and a passing build mean (`[specs]`, the `[verification]` levels, `allow_unknown` and, since 1.6 (unreleased), `solver` and `allow_runtime_checks`, `[lints] misleading_contracts`) are approved too, since 1.5 ( [#214](https://github.com/fastc-lang/fastC/issues/214)): `fastc spec approve` records them in `specs.lock`, and a different setting, such as `[specs] weakened = "warn"` added in the same change that weakens a spec, is an unapproved item `policy` that fails the build, whatever its own modes say ([The gate settings](../cli/spec.md#the-gate-settings)).

After reviewing a change (`fastc spec check` shows the approved and the current version, and how it got weaker), a person runs `fastc spec approve`. It asks for confirmation on the terminal and writes `specs.lock`, which is committed with the spec change. Doc comments and formatting are not part of the approved form.

**Coding agents must never edit `specs/`, `specs.lock` or the gate's settings in `fastc.toml` to make a check pass, never drop an `@implements`, and never run `fastc spec approve`.** If a spec looks wrong, the agent should stop and say what it would change and why. The MCP server has no tool that approves anything.

On its own the lock is a record, not a lock against an agent with write access: the agent could edit both files. Since 1.5 a project can list its approvers in `fastc.toml` (`[specs] approvers`, SSH public keys); every approval must then be signed by one of them, so an agent's `fastc spec approve --yes` is rejected unless it can use an approver's key ([Signed approvals](../cli/spec.md#signed-approvals)). Either way, make approval a step the agent cannot take in CI, with `CODEOWNERS` on `specs/`, `specs.lock` and `fastc.toml` and a label only maintainers can apply. The [`fastc spec` reference](../cli/spec.md#ci-recipe) has a complete workflow.

## Limitations

- A spec clause calls only the spec file's own predicates (since 1.6 (unreleased)); it can't call a function from `src/`.
- Spec files cannot import each other, and their types are not visible from `src/`.
- No generic specs, and no `@implements` on impl methods.
- `@implements` in a dependency's modules is bound against the root project's `specs/`.
- `fastc compile`, `fastc check` and `fastc prove` on a file bind specs but do not apply the approval gate; `fastc build`, `fastc run` and `fastc spec check` do.
