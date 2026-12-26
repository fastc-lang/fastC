# Modules

fastC has a small but strict module system. `mod foo;` declares a
module loaded from `src/foo.fc`; `mod foo { ... }` is an inline
module body; `use mod::item;` imports a name from another module.

Modules may also carry optional but structurally checked headers:
`//! @module / @owns / @arch / @depends / @threading / @invariants`
lines at the top of a `mod` body. Lenient mode (the only mode
available today) accepts header-less modules; a module with even one `//!` line must
declare every required key.

## Basic module shapes

The compiler joins function path components with `__` for verification
and C emission. Declaring both `legacy::helper` and a top-level
`legacy__helper` would give them the same generated name. The resolver
reports both paths so you can rename one of the functions or modules.

Construct a struct by path, for example `let p = geometry::Point { x: 3 };`,
without importing its name. Inside a nested module the first path component
resolves in the nearest enclosing scope. Refinement checks on each field
use the declaration selected by that path.

`use inventory::Event;` imports the enum and its variants (since 1.6), so
`Event_Added(4)` works as in `inventory` itself. Without importing the enum,
name the variant by its path, `inventory::Event_Added(4)`; see
[Importing an enum imports its variants](structs-enums.md#importing-an-enum-imports-its-variants).

An inline module body lives in the same file:

```fastc
mod legacy {
    pub fn helper(x: i32) -> i32 {
        return (x + 1);
    }
}

fn main() -> i32 {
    return legacy::helper(0);
}
```

An external module declaration loads its body from `src/<name>.fc`.
In a project with `src/main.fc` and `src/helper.fc` (this needs two
files, so it is not compiled by the doc test):

```text
// src/main.fc
mod helper;

fn main() -> i32 {
    return helper::run();
}

// src/helper.fc
pub fn run() -> i32 {
    return 0;
}
```

If the file is missing, `fastc build` stops with
`module 'helper' not found, searched: ...`.

`pub` marks an item as visible to other modules. Items without `pub`
are module-private and resolve only inside the declaring scope.

Since 1.3, this is enforced for functions: a `fn` declared
without `pub` inside a module can be called from that module and the
modules nested in it, and nowhere else. Calling it from outside, by path
(`helper::run()`) or through `use helper::run;`, is an error that names
the module and suggests `pub fn`, and `use helper::*;` does not import
it. Earlier versions accepted such calls. Methods in `impl` blocks are
not affected.

## Module headers

The full shape of a header-bearing module:

```fastc
mod tested {
    //! @module = "tested"
    //! @owns = "tested"
    //! @arch = "core"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "non-negative inputs"

    pub fn double(x: i32) -> i32 {
        return (x + x);
    }
}
```

Six required keys. Every `//!` line sits inside the `{ ... }` block
at the top of the body. The parser stops absorbing header lines at
the first non-`//!` token.

Each value is one double-quoted string. Put comments on their own `//`
line: since 1.4 text after the closing quote is an error, where before
it silently became part of the value and could make an `@owns` or
`@arch` check pass that should fail
([#170](https://github.com/fastc-lang/fastC/issues/170)):

<!-- doc-test: expect-error "unexpected text `// note` after the value of module header" -->
```fastc
mod shared_owner {
    //! @module = "shared_owner"
    //! @owns = "shared"  // note
    //! @arch = "core"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "none"
    pub fn one() -> i32 { return 1; }
}

fn main() -> i32 {
    return (shared_owner::one() - 1);
}
```

### `@module`

Display name for the module. Conventionally matches the `mod` decl
name, though the compiler doesn't require it. Used by `fastc explain`
and the diagnostic surface when it has to identify the module by
name.

### `@owns`

Comma-separated list of namespaces this module is the sole owner of.
A single module typically owns one namespace that matches its own
name; library modules sometimes own several adjacent ones.

```c
//! @owns = "logging, log_format, log_sink"
```

Globally unique across the whole compilation unit — two modules
claiming the same `@owns` value is a compile error (see
[Cross-module checks](#cross-module-checks)).

### `@arch`

Architectural layer the module belongs to. Layers form a DAG; a
lower layer cannot depend on a higher one. Ordering is implicit —
the first module to declare a given `@arch` value pins it to the
"lowest" rank, subsequent distinct values rank higher in declaration
order.

Common values in practice: `"core"`, `"runtime"`, `"adapters"`,
`"app"`.

### `@depends`

Comma-separated list of modules this one may import from. An empty
string is valid for leaf modules with no cross-module imports:

```c
//! @depends = ""
```

Every `use mod::X` in the body must point at a module listed in
`@depends` (or at `std::` / `core::`, which are exempt). The check
fires only on modules that themselves declare a header — legacy
header-less modules are not retro-audited.

### `@threading`

One of `"single"`, `"thread_safe"`, or `"concurrent"`. Documentation
in v1.x — a hook for tooling and reviewers, not yet enforced by the
compiler. The key is mandatory in any complete header so the
intent is recorded explicitly rather than assumed.

### `@invariants`

Free-text invariants the module promises to uphold. Multiple
`@invariants` lines accumulate:

```c
//! @invariants = "buffer length fits in i32"
//! @invariants = "no item is dropped twice"
```

Lifted into the `fastc explain` JSON output and surfaced by the
review tooling. Unlike `@requires` / `@ensures` on functions
(see [Contracts](contracts.md)), `@invariants` is informational —
it is not discharged by the SMT solver.

## Cross-module checks

When at least one module in the file declares a header, three
structural checks fire across every header-bearing module. Modules
without a header are skipped entirely in lenient mode.

### `@owns` uniqueness

Two modules claiming `@owns = "shared"` is a compile error:

<!-- doc-test: expect-error "is claimed by both 'alpha' and" -->
```fastc
mod alpha {
    //! @module = "alpha"
    //! @owns = "shared"
    //! @arch = "core"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "ok"
    pub fn one() -> i32 { return 1; }
}

// beta claims `shared` too: rejected
mod beta {
    //! @module = "beta"
    //! @owns = "shared"
    //! @arch = "core"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "ok"
    pub fn two() -> i32 { return 2; }
}

fn main() -> i32 {
    return (alpha::one() - 1);
}
```

Diagnostic:

```text
@owns namespace 'shared' is claimed by both 'alpha' and 'beta'.
Each namespace must have exactly one owner module.
```

### `@depends` exhaustiveness

Every `use mod::X` from a header-bearing module must name a
module in the declared `@depends` list:

<!-- doc-test: expect-error "module 'app' uses 'log' but does not declare it in" -->
```fastc
mod app {
    //! @module = "app"
    //! @owns = "app"
    //! @arch = "app"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "ok"

    // @depends is empty, but app uses log: rejected
    use log::info;
    pub fn run() -> void { info(cstr("hi")); }
}

fn main() -> i32 {
    app::run();
    return 0;
}
```

Diagnostic:

```text
module 'app' uses 'log' but does not declare it in @depends.
Add 'log' to the @depends list at the top of the module.
```

`std::` and `core::` imports are exempt — the prelude is always
available without listing it.

### `@arch` DAG layering

A module whose `@arch` ranks lower than another cannot depend on
the higher-ranked one. The first distinct `@arch` value encountered
ranks lowest:

<!-- doc-test: expect-error "module 'bottom' (arch='lower') depends on 'top'" -->
```fastc
// `lower` is declared first, so it ranks 0; `upper` ranks 1.
mod bottom {
    //! @module = "bottom"
    //! @owns = "bottom"
    //! @arch = "lower"
    //! @depends = "top"
    //! @threading = "single"
    //! @invariants = "ok"

    use top::ping;
    pub fn call_top() -> i32 { return ping(); }
}

mod top {
    //! @module = "top"
    //! @owns = "top"
    //! @arch = "upper"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "ok"

    pub fn ping() -> i32 { return 1; }
}

fn main() -> i32 {
    return (bottom::call_top() - 1);
}
```

Diagnostic:

```text
module 'bottom' (arch='lower') depends on 'top' (arch='upper').
Architecture layering is a DAG — lower layers cannot depend on
higher layers.
```

To fix: flip the declaration order so `top` ranks lowest and
`bottom` depends downward, or merge the modules if the layering
was incidental.

## Strict mode

By default (lenient mode) header-less modules pass untouched. Since 1.4
a project can require a header on every inline module:

```toml
[package]
name = "app"
strict_modules = true
```

With it, every inline `mod name { ... }` in the project's own source
files (the entry file and the module files under its directory) must
have a complete header, or `fastc build`, `fastc run`, `fastc check` and
`fastc compile` of a file in the project fail with:

```text
module 'm' is missing the mandatory `//!` header (`strict_modules = true` in fastc.toml).
```

A module loaded from a file with `mod name;`, the modules of
dependencies, and the prelude's modules are not required to have one.
Before 1.4 the manifest rejected the key
([#171](https://github.com/fastc-lang/fastC/issues/171)).

## Partial headers are rejected

A module with even one `//!` line must declare every required key.
A partial header is always a compile error: lenient mode lets a module
opt out of the header system entirely, not declare half of it:

<!-- doc-test: expect-error "module 'partial' has a partial header (missing @arch)" -->
```fastc
mod partial {
    //! @module = "partial"
    //! @owns = "partial"
    // missing @arch, @depends, @threading, @invariants
    pub fn id(x: i32) -> i32 { return x; }
}

fn main() -> i32 {
    return partial::id(0);
}
```

Diagnostic:

```text
module 'partial' has a partial header (missing @arch). A `//!`
block must declare every required key.
```

One diagnostic per missing key, so the fix is a single edit pass.

## The modules array in `fastc explain` JSON

`fastc explain <file>` JSON output now carries a top-level `modules`
array with each header-bearing module's parsed fields:

```json
{
  "file": "src/main.fc",
  "modules": [
    {
      "name": "tested",
      "module": "tested",
      "owns": ["tested"],
      "arch": "core",
      "depends": [],
      "threading": "single",
      "invariants": ["non-negative inputs"]
    }
  ],
  "functions": [...]
}
```

Header-less modules are omitted from the array — the field is only
present for modules that have opted in. Useful for review tooling
that wants to render an architecture map without re-parsing source.

## Cross-links

- CLI: [`fastc explain`](../cli/explain.md) — emits the modules array
- [fastc-core](fastc-core.md) — the prelude modules (`cli`, `log`,
  `json`, `toml`, `http`, `time`, codecs, `crypto`, `regex`, ...)
- [Capabilities](capabilities.md) — `Cap*` tokens are typically
  threaded across module boundaries
