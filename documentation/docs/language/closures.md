# Closures and function types

Functions are values in fastC. A function type is written
`fn(ParamTypes) -> Return`; a named function, or a closure, can be stored
in a variable of that type, passed as an argument and called.

## Function types

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

@requires((x >= -715827882) && (x <= 715827882))
fn triple(x: i32) -> i32 {
    return (x * 3);
}

@requires(x < 2147483647)
fn add_one(x: i32) -> i32 {
    return (x + 1);
}

fn apply(f: fn(i32) -> i32, x: i32) -> i32 {
    return f(x);
}

fn main() -> i32 {
    let g: fn(i32) -> i32 = triple;
    let a: i32 = apply(g, 4);
    let b: i32 = apply(add_one, 29);
    if ((a != 12) || (b != 30)) {
        return 1;
    }
    print_int((a + b));
    put_char(10);
    return 0;
}
```

```text
42
```

In C, a function type becomes a function-pointer `typedef` and the call is
an indirect call. `unsafe fn(...) -> T` is the type of an `unsafe fn`, which
may only be called inside `unsafe`.

## Closures

A closure is an anonymous function written inline:
`|x: i32, y: i32| -> i32 { ... }`, or `|| -> T { ... }` with no
parameters. Parameter types and the return type are always written; the
body is a block with `return`, like any function.

<!-- doc-test: run-stdout -->
```fastc
use vec::new;
use vec::push;
use vec::map;
use vec::reduce;
use vec::release;
use io::print_i64;
use io::put_char;

fn main() -> i32 {
    let v: Vec[i32] = new(0);
    push(addrm(v), 1);
    push(addrm(v), 2);
    push(addrm(v), 3);
    let squares: Vec[i64] = map(addr(v), |x: i32| -> i64 {
        return cast(i64, x) * cast(i64, x);
    });
    let total: i64 = reduce(addr(squares), cast(i64, 0), |acc: i64, x: i64| -> i64 {
        return math::add_sat_i64(acc, x);
    });
    release(addrm(v));
    release(addrm(squares));
    print_i64(total);
    put_char(10);
    return 0;
}
```

```text
14
```

The compiler lifts each closure to a top-level C function, so a closure
costs exactly what a named function does. The prelude's higher-order
functions (`vec::map`, `vec::filter`, `vec::reduce`, `vec::for_each`,
`vec::any`, `vec::all`, `hashmap::for_each_entry`) take closures or named
functions.

## What a closure can see

A closure sees its own parameters, top-level names (functions, constants)
and outer `let` bindings whose initialiser is a literal (`let step: i32 =
10;`, including a negated literal) and that are never assigned or passed
to `addrm` anywhere in the function: the literal is copied into the
closure. Any other outer variable is an error:

<!-- doc-test: expect-error "undefined name 'base'" -->
```fastc
fn main() -> i32 {
    let base: i32 = (2 + 3);
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + base); };
    return f(1);
}
```

There is no captured environment, so a closure cannot read or change a
local variable's current value. Pass what it needs as a parameter instead.
A literal-initialised binding that is assigned anywhere in the function
is not a constant, so a closure that refers to it is rejected too (before
1.4 the closure silently used the initial literal,
[#192](https://github.com/fastc-lang/fastC/issues/192)):

<!-- doc-test: expect-error "undefined name 'step'" -->
```fastc
fn main() -> i32 {
    let step: i32 = 10;
    step = 11;
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
    return f(0);
}
```

## Verification

The verifier generates call-site obligations for direct calls and calls
through a local function pointer. A call through a function-typed
parameter has no statically known callee, so it gets none (see
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md)).
A function whose name is used as a value always keeps its `@requires`
entry check, so a violated precondition still stops the program.

## See Also

- [Generics, traits and methods](traits-generics.md)
- [Functions](functions.md)
- [fastc-core](fastc-core.md) - the higher-order `vec` functions
- Examples: `examples/fn_ptr.fc`, `examples/closure_demo.fc`,
  `examples/vec_higher_order_demo.fc`
