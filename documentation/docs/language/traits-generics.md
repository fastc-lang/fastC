# Generics, traits and methods

fastC has generic functions and structs, traits with trait bounds, and
methods defined in `impl` blocks. All of it is resolved at compile time:
each generic function or struct is copied once per set of type arguments
it is used with (monomorphisation), and a method call becomes a direct
call to a C function. There is no dynamic dispatch, no trait objects and
no runtime type information.

## Generic functions

Type parameters go in square brackets after the name. Callers do not
write type arguments; they are inferred from the arguments.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn id[T](x: T) -> T {
    return x;
}

fn first[A, B](a: A, b: B) -> A {
    return a;
}

fn main() -> i32 {
    let a: i32 = id(7);
    let flag: bool = id(true);
    let b: i32 = first(35, flag);
    print_int((a + b));
    put_char(10);
    return 0;
}
```

```text
42
```

The generated C has one function per instantiation (`id_i32`,
`id_bool`, `first_i32_bool`).

## Generic structs

A struct can take type parameters too. The type is written with its
arguments, `Pair[i32, bool]`; a struct literal infers them from its
fields.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

struct Pair[A, B] {
    first: A,
    second: B,
}

fn main() -> i32 {
    let pi: Pair[i32, bool] = Pair { first: 7, second: true };
    let pf: Pair[f64, i32] = Pair { first: 1.5, second: 42 };
    print_int((pi.first + pf.second));
    put_char(10);
    return 0;
}
```

```text
49
```

The type is always written with one argument per parameter: `Pair`
alone has no C type, so `fn f(p: Pair)` is an error (`` `Pair` needs type
arguments: `Pair[A, B]` ``), and so are `Pair[i32]` and type arguments
on a struct that takes none.

The safety rules read an instance's fields with its type arguments in
place: `Pair[Str, i32]` owns its string and is moved like it,
`Pair[mref(i32), u8]` is an `mref` for the no-alias rule, and a struct
with a `slice(u8)` field holds a slice whatever its arguments, so a view
of a vector can't ride out of a call in it. A generic struct may name
itself through a pointer with its own parameters
(`next: opt(ref(Node[T]))`) or with a closed type (`ref(Node[i32])`),
but not with a type that wraps a parameter (`ref(Node[opt(T)])` inside
`Node[T]`), which would need infinitely many instantiations.

The standard library's containers are generic structs: `Vec[T]` and
`HashMap[K, V]` (see [fastc-core](fastc-core.md)).

## Methods: `impl` blocks

`impl Type { ... }` attaches functions to a type. A method's first
parameter is `self`, of type `ref(Self)` (read-only) or `mref(Self)`
(may modify the value). Call it with `value.method(args)`.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

struct Counter {
    n: i32,
}

impl Counter {
    fn get(self: ref(Self)) -> i32 {
        return self.n;
    }

    fn bump(self: mref(Self), by: i32) -> bool {
        let next: i64 = cast(i64, self.n) + cast(i64, by);
        if ((next < -2147483648) || (next > 2147483647)) {
            return false;
        }
        self.n = cast(i32, next);
        return true;
    }
}

fn main() -> i32 {
    let c: Counter = Counter { n: 1 };
    let m: mref(Counter) = addrm(c);
    if (!m.bump(41)) {
        return 1;
    }
    print_int(c.get());
    put_char(10);
    return 0;
}
```

```text
42
```

A `ref(Self)` method can be called on a value directly (`c.get()`); the
compiler passes its address. A `mref(Self)` method needs a mutable
reference, so call it through one (`addrm(c).bump(41)` or, as above, a
`mref` binding): taking `addrm` is the visible sign that the value may
change. In the generated C, `c.get()` is `Counter_get(&c)`.

Methods are ordinary functions, so they can carry contracts and
annotations (`@requires`, `@ensures`, `@pure`, ...) above `fn`.

## Traits

A trait declares method signatures, without bodies. `impl Trait for Type`
provides them for one type.

```fastc
trait Area {
    fn area(self: ref(Self)) -> i64;
}

struct Rect {
    w: i32,
    h: i32,
}

struct Square {
    side: i32,
}

impl Area for Rect {
    fn area(self: ref(Self)) -> i64 {
        return (cast(i64, self.w) * cast(i64, self.h));
    }
}

impl Area for Square {
    fn area(self: ref(Self)) -> i64 {
        return (cast(i64, self.side) * cast(i64, self.side));
    }
}

fn main() -> i32 {
    let r: Rect = Rect { w: 3, h: 4 };
    let s: Square = Square { side: 2 };
    if ((r.area() == 12) && (s.area() == 4)) {
        return 0;
    }
    return 1;
}
```

Traits have no default methods, no associated types and no generic
parameters of their own.

## Trait bounds

`T: Trait` limits a type parameter to types that implement the trait, and
lets the body call the trait's methods on values of type `T`. Several
bounds are joined with `+` (`T: Eq + Ord`).

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

trait Area {
    fn area(self: ref(Self)) -> i32;
}

struct Square {
    side: i32,
}

impl Area for Square {
    fn area(self: ref(Self)) -> i32 {
        if ((self.side < 0) || (self.side > 46340)) {
            return -1;
        }
        return (self.side * self.side);
    }
}

fn twice(value: i32) -> i32 {
    if ((value < 0) || (value > 1073741823)) {
        return -1;
    }
    return (value * 2);
}

fn double_area[T: Area](shape: T) -> i32 {
    return twice(shape.area());
}

fn main() -> i32 {
    print_int(double_area(Square { side: 5 }));
    put_char(10);
    return 0;
}
```

```text
50
```

`double_area` is specialised to `double_area_Square`, and `shape.area()`
becomes a direct call to `Square_area`.

## Built-in traits

The prelude declares six traits:

| Trait | Method | Implemented for |
|---|---|---|
| `Eq` | `fn eq(self: ref(Self), other: ref(Self)) -> bool` | every primitive type |
| `Ord` | `fn less_than(self: ref(Self), other: ref(Self)) -> bool` | every numeric primitive (not `bool`) |
| `Copy` | none (marker) | every primitive type |
| `Drop` | `fn drop(self: mref(Self)) -> void` | user types that opt in |
| `Hash` | `fn hash(self: ref(Self)) -> usize` | every integer type and `Str` (used by `HashMap` keys) |
| `Clone` | `fn clone(self: ref(Self)) -> Self` | user types that opt in |

So a generic maximum works for every numeric type with no extra code:

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn larger[T: Ord](a: T, b: T) -> T {
    if (a.less_than(addr(b))) {
        return b;
    }
    return a;
}

fn main() -> i32 {
    let mi: i32 = larger(7, 35);
    let mf: f64 = larger(1.5, 2.5);
    if ((mi != 35) || (mf != 2.5)) {
        return 1;
    }
    print_int((mi + cast(i32, mf)));
    put_char(10);
    return 0;
}
```

```text
37
```

### `Drop`

A type that implements `Drop` has its `drop` method called automatically
when a variable of that type goes out of scope, in reverse order of
declaration, before each `return`.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

struct Resource {
    id: i32,
}

impl Drop for Resource {
    fn drop(self: mref(Self)) -> void {
        print_int(self.id);
        put_char(10);
    }
}

fn main() -> i32 {
    let a: Resource = Resource { id: 1 };
    let b: Resource = Resource { id: 2 };
    return 0;
}
```

```text
2
1
```

For cleanup that is not tied to one type, use
[`defer`](control-flow.md).

## What is not supported

- No explicit type arguments at a call (`id[i32](7)` is a parse error).
- No trait objects or dynamic dispatch; every call is resolved at compile
  time.
- A caller's proof does not assume a generic callee's `@ensures`
  (see [THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md),
  modular verification); the callee's own checks still run.
- Spec functions (`spec fn` in a `.fcs` file) cannot be generic.

## See Also

- [Closures and function types](closures.md)
- [Structs and Enums](structs-enums.md)
- [Grammar: traits and impls](../reference/grammar.md#traits-and-impls)
- Examples: `examples/generic_id.fc`, `examples/generic_struct.fc`,
  `examples/methods.fc`, `examples/traits.fc`, `examples/builtin_traits.fc`,
  `examples/drop.fc`
