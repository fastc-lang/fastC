# Structs and Enums

FastC supports user-defined types through structs and enums.

## Structs

Structs group related data together.

### Declaration

```fastc
struct Point {
    x: i32,
    y: i32,
}

struct Rectangle {
    origin: Point,
    width: i32,
    height: i32,
}
```

### Documenting fields

*Since 1.6.* A `///` doc comment documents the field below it, as it
documents an item. `fastc fmt` keeps it with the field, and the language
server shows it when you hover the field:

```fastc
/// A token of the tokenizer.
struct Token {
    /// The token's kind.
    kind: u8,
    /// Byte offset of its first byte.
    start: usize,
}
```

`///` with no field after it, before the closing `}`, is an error; write
`//` for a comment that documents nothing. Enum variants, trait and impl
methods and the items of an `extern` block take `///` the same way.

### Creating Instances

Use struct literals. Every field must be given:

```fastc
struct Point {
    x: i32,
    y: i32,
}

struct Rectangle {
    origin: Point,
    width: i32,
    height: i32,
}

fn main() -> i32 {
    let p: Point = Point { x: 10, y: 20 };
    let rect: Rectangle = Rectangle {
        origin: Point { x: 0, y: 0 },
        width: 100,
        height: 50,
    };

    // Field access
    let x_coord: i32 = p.x;
    let area: i64 = cast(i64, rect.width) * cast(i64, rect.height);

    // Modifying fields
    p.x = 10;
    rect.origin.y = 20;
    if ((area == cast(i64, 5000)) && (x_coord == 10) && (rect.origin.y == 20)) {
        return 0;
    }
    return 1;
}
```

### Passing Structs

By value (copied):

```fastc
struct Point {
    x: i32,
    y: i32,
}

fn print_point(p: Point) -> void {
    // p is a copy
    io::print_int(p.x);
}
```

By reference (efficient for large structs). A field is reached through
a reference either with `deref(p).x` or directly as `p.x`:

```fastc
struct Point {
    x: i32,
    y: i32,
}

fn move_point(p: mref(Point), dx: i32, dy: i32) -> void {
    deref(p).x = deref(p).x + dx;
    p.y = p.y + dy;
}

fn main() -> i32 {
    let p: Point = Point { x: 1, y: 2 };
    move_point(addrm(p), 10, 20);
    return (p.x - 11) + (p.y - 22);
}
```

### Recursive structs

A struct can't contain itself by value, directly or through a field, an
`opt` / `res`, an array, another struct, an enum payload or a generic
instance: `next: opt(List)` would give `List` no finite size, and is
rejected (since 1.6, [#425](https://github.com/fastc-lang/fastC/issues/425)):

<!-- doc-test: expect-error "contains itself by value" -->
```fastc
struct List {
    value: i32,
    next: opt(List),
}

fn main() -> i32 {
    return 0;
}
```

Link through an indirection instead. Keeping the nodes in a `Vec` (an
arena, as for [recursive enums](#recursive-data-arenas)) and linking them
by index is the usual way; a `Vec[List]` field, a `ref(List)` or a
`raw(List)` also has a finite size:

<!-- doc-test: run-stdout -->
```fastc
struct Node {
    value: i32,
    next: opt(usize),
}

fn linked(nodes: mref(Vec[Node])) -> bool {
    if let second = unwrap_checked(vec::pop(nodes)) {
        if let index = unwrap_checked(second.next) {
            if let first = unwrap_checked(vec::pop(nodes)) {
                return ((index == cast(usize, 0)) && (second.value == 2) && (first.value == 1));
            }
        }
    }
    return false;
}

fn main() -> i32 {
    // The seed sets the element type. The vector starts empty.
    let nodes: Vec[Node] = vec::new(Node { value: 0, next: none(usize) });
    vec::push(addrm(nodes), Node { value: 1, next: none(usize) });
    vec::push(addrm(nodes), Node { value: 2, next: some(cast(usize, 0)) });
    let valid: bool = linked(addrm(nodes));
    vec::release(addrm(nodes));
    if (valid) {
        io::println(cstr("2 -> 1"));
        return 0;
    }
    return 1;
}
```

```text
2 -> 1
```

### C-Compatible Layout

Use `@repr(C)` for guaranteed C-compatible memory layout:

```fastc
@repr(C)
struct CPoint {
    x: i32,
    y: i32,
}
```

This is required when:

- Passing structs to C functions
- Reading structs from files or network
- Interfacing with hardware

## Enums

`use inventory::Event;` imports the enum and its variants (since 1.6), so
`Event_Added(4)` works as in `inventory` itself. Without importing the enum,
name the variant by its path, `inventory::Event_Added(4)`; see
[Importing an enum imports its variants](#importing-an-enum-imports-its-variants).

Enums define a type with a fixed set of variants.

### Simple Enums

```fastc
enum Color {
    Red,
    Green,
    Blue,
}

enum Direction {
    North,
    South,
    East,
    West,
}
```

A variant can be documented with `///` (since 1.6):

```fastc
enum Kind {
    /// A run of letters.
    Word,
    /// A run of digits.
    Number,
}
```

### Using Enums

A variant is named `Enum_Variant`, which is also its name in the
generated C. Variants compare with `==` and `!=`:

```fastc
enum Color {
    Red,
    Green,
    Blue,
}

fn main() -> i32 {
    let color: Color = Color_Red;
    if (color == Color_Red) {
        return 0;
    }
    return 1;
}
```

`Color::Red` is not a variant name and is rejected ("undefined name").

### Switch on Enums

```fastc
enum Color {
    Red,
    Green,
    Blue,
}

fn color_code(c: Color) -> i32 {
    switch (c) {
        case Color_Red:
            return 0xFF0000;
        case Color_Green:
            return 0x00FF00;
        case Color_Blue:
            return 0x0000FF;
        default:
            return 0;
    }
}
```

### Enums with Data

Since 1.6 a variant can carry data: a list of payload types
in parentheses ([RFC 0011](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0011-sum-types-match.md)).
A payload variant is built by calling it, `E_V(a, b)`; a variant without
data is still the value `E_W`. A value is inspected with
[`match`](#match), which must handle every variant, with
[`if let`](#if-let-with-a-variant), or with [`is(e, E_V)`](#is):

```fastc
enum Shape {
    Circle(i32),
    Rect(i32, i32),
    Empty,
}

fn area(s: Shape) -> i32 {
    match s {
        Shape_Circle(r) => {
            // Negative dimensions and areas outside i32 return -1.
            if ((r < 0) || (r > 26754)) {
                return -1;
            }
            return (3 * (r * r));
        }
        Shape_Rect(w, h) => {
            let product: i64 = cast(i64, w) * cast(i64, h);
            if ((w < 0) || (h < 0) || (product > cast(i64, 2147483647))) {
                return -1;
            }
            return cast(i32, product);
        }
        Shape_Empty => {
            return 0;
        }
    }
}

fn main() -> i32 {
    let a: i32 = area(Shape_Rect(2, 3));
    let b: i32 = area(Shape_Empty);
    if ((a == 6) && (b == 0)) {
        return 0;
    }
    return 1;
}
```

A payload can be any value type: integers, floats, `bool`, structs, other
enums, `opt` / `res`, references and slices, and owning types such as
`Str` or `Vec[T]`. It can't be `void` or an array by value. `@repr` only
applies to enums without data. An enum can take type parameters: see
[Generic enums](#generic-enums).

#### Recursive data: arenas

An enum can't contain itself by value: `Add(Expr, Expr)` would have no
finite size, and is rejected. Keep the nodes in a `Vec` (an *arena*) and
refer to them by index. Nodes stay plain values, the whole tree is
released with one call, and each node has a stable integer ID for side
tables:

<!-- doc-test: expect-error "contains itself by value" -->
```fastc
enum Expr {
    Num(i64),
    Add(Expr, Expr),
}

fn main() -> i32 {
    return 0;
}
```

```fastc
enum Expr {
    Num(i64),
    Add(usize, usize),
    Neg(usize),
}

fn eval(nodes: ref(Vec[Expr]), i: usize, depth: i32) -> i64 {
    if (depth > 64) {
        return cast(i64, 0);
    }
    if (i >= vec::len(nodes)) {
        return cast(i64, 0);
    }
    match vec::get(nodes, i) {
        Expr_Num(n) => {
            return n;
        }
        Expr_Add(a, b) => {
            let l: i64 = eval(nodes, a, depth + 1);
            let r: i64 = eval(nodes, b, depth + 1);
            if ((l > cast(i64, 1000000)) || (r > cast(i64, 1000000))) {
                return cast(i64, 0);
            }
            if ((l < cast(i64, -1000000)) || (r < cast(i64, -1000000))) {
                return cast(i64, 0);
            }
            return (l + r);
        }
        Expr_Neg(a) => {
            let v: i64 = eval(nodes, a, depth + 1);
            if ((v > cast(i64, 1000000)) || (v < cast(i64, -1000000))) {
                return cast(i64, 0);
            }
            return -v;
        }
    }
}

fn main() -> i32 {
    let nodes: Vec[Expr] = vec::new(Expr_Num(cast(i64, 0)));
    vec::push(addrm(nodes), Expr_Num(cast(i64, 2)));
    vec::push(addrm(nodes), Expr_Num(cast(i64, 40)));
    vec::push(addrm(nodes), Expr_Add(cast(usize, 0), cast(usize, 1)));
    let v: i64 = eval(addr(nodes), cast(usize, 2), 0);
    vec::release(addrm(nodes));
    if (v == cast(i64, 42)) {
        return 0;
    }
    return 1;
}
```

A payload may also hold a `Vec` of its own enum (`Items(Vec[Value])`):
the `Vec` holds a pointer, so the size is finite.

### Match

`match e { PATTERN => { ... } ... }` runs the arm whose pattern matches.
A pattern is a variant with one name (or `_`) per payload value,
`E_V(x, _)`; a variant without data, `E_W`; or `_`, which matches
anything and must come last. Patterns are one level deep: test a nested
value inside the arm.

Every `match` is **exhaustive**: each variant needs exactly one arm, or a
final `_` arm covers what is left. A missing variant is a compile error
that lists the arms to add:

<!-- doc-test: expect-error "non-exhaustive match on `Shape`" -->
```fastc
enum Shape {
    Circle(i32),
    Rect(i32, i32),
    Empty,
}

fn area(s: Shape) -> i32 {
    match s {
        Shape_Circle(r) => {
            return r;
        }
    }
    return 0;
}

fn main() -> i32 {
    return area(Shape_Empty);
}
```

A `_` arm when every variant already has one is an error too, so that a
variant added later is not silently swallowed: prefer listing every
variant. `match` also works on enums without data and on `opt` / `res`
(`some(x)`, `none`, `ok(v)`, `err(e)`), with the same rule:

```fastc
fn first_or(v: opt(i32), d: i32) -> i32 {
    match v {
        some(x) => {
            return x;
        }
        none => {
            return d;
        }
    }
}

fn main() -> i32 {
    return first_or(none(i32), 0);
}
```

`match` is a statement. To compute a value, assign it in each arm or
`return` from each arm. The scrutinee is evaluated once; parentheses
around it are optional (`match e {` and `match (e) {`). `break` and
`continue` in an arm apply to the enclosing loop. Integers are matched
with [`switch`](control-flow.md#switch-statements).

**Binders are copies.** Each name in a pattern is a new local holding a
copy of that payload value. When a payload owns memory (a `Str`, a `Vec`),
binding it *moves* it out of the matched value
([heap ownership](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0008-heap-ownership.md)):
matching a local consumes it in that arm, and matching through a
reference may not bind it (write `_` instead):

<!-- doc-test: expect-error "cannot move a `Str` value out of memory behind a reference" -->
```fastc
enum Tok {
    Ident(Str),
    Num(i64),
}

fn is_ident(t: ref(Tok)) -> bool {
    match t {
        Tok_Ident(name) => {
            discard(addr(name));
            return true;
        }
        Tok_Num(_) => {
            return false;
        }
    }
}

fn main() -> i32 {
    return 0;
}
```

Matching through a reference is fine for payloads that own nothing
(`match p { Tok_Num(n) => ... }` with `p: ref(Tok)`), and `Tok_Ident(_)`
binds nothing.

### If let with a variant

`if let E_V(x, y) = e { ... } else { ... }` runs the first block when `e`
holds `E_V`; the else block is optional and there is no exhaustiveness
rule:

```fastc
enum Shape {
    Circle(i32),
    Rect(i32, i32),
}

fn width(s: Shape) -> i32 {
    if let Shape_Rect(w, _) = s {
        return w;
    } else {
        return 0;
    }
}

fn main() -> i32 {
    if (width(Shape_Rect(4, 2)) == 4) {
        return 0;
    }
    return 1;
}
```

### Is

`is(e, E_V)` is a `bool`: does `e` hold variant `E_V`? It names the
variant without its payload, and can be used in contracts:

```fastc
enum Tok {
    Num(i64),
    Eof,
}

@ensures(is(result, Tok_Eof))
fn end() -> Tok {
    return Tok_Eof;
}

fn main() -> i32 {
    if (is(end(), Tok_Num)) {
        return 1;
    }
    return 0;
}
```

Values of an enum with data can't be compared with `==` (the payload
might be a float or a `Str`); use `match` or `is`. (`is` is contextual: a
program that defines its own function `is` calls that.)

### Generic enums

Since 1.6 (unreleased) an enum can take type parameters, like a generic
struct: `enum Maybe[T] { Nothing, Just(T) }`. Each instantiation the
program uses (`Maybe[i32]`, `Maybe[Str]`) becomes its own tagged union in
C, named after the enum and its type arguments (`Maybe_i32`, with the
constructor `Maybe_i32_Just`). The source always writes the variant as
`Maybe_Just`:

```fastc
enum Maybe[T] {
    Nothing,
    Just(T),
}

enum Either[L, R] {
    Left(L),
    Right(R),
}

fn or_else[T](m: Maybe[T], fallback: T) -> T {
    match m {
        Maybe_Just(x) => {
            return x;
        }
        Maybe_Nothing => {
            return fallback;
        }
    }
}

fn main() -> i32 {
    let a: Maybe[i64] = Maybe_Just(5);
    let b: Maybe[i64] = Maybe_Nothing;
    let c = Maybe_Just(true);
    let e: Either[i32, bool] = Either_Left(2);
    if (is(c, Maybe_Just) && is(e, Either_Left)) {
        if ((or_else(a, cast(i64, 0)) == cast(i64, 5)) && (or_else(b, cast(i64, 0)) == cast(i64, 0))) {
            return 0;
        }
    }
    return 1;
}
```

A constructor takes its type arguments from what the context expects (a
`let` with a type, a return type, a parameter, a field) or else from its
values, as a call to a generic function does (`Maybe_Just(true)` is a
`Maybe[bool]`). A unit variant holds no value, so it needs the context:
`let m = Maybe_Nothing;` is an error that asks for a type
(`let m: Maybe[i32] = Maybe_Nothing;`). A type parameter no value fixes
(`Either_Left(2)` leaves `R` open) needs the context too.

`match`, `if let` and `is` work on every instantiation, and a `match` on
one is exhaustive like any other. The rules for payloads apply after
substitution: `Maybe[Str]` owns its string and is moved like it,
`Maybe[ref(i32)]` holds a reference, and `Maybe[mref(i32)]` is an `mref`
for the no-alias rule. Inside a generic function, binding a `T` payload
through a reference copies a `T`, so such a function can't be called with
an owning `T` (as for any generic function that copies its `T`).

Each type parameter must appear in some payload, takes no bound, and the
enum is written with one type argument per parameter (`Maybe` alone, or
`Maybe[i32, u8]`, is an error). A generic enum recurses only through a
pointer type, with its own parameters: `Branch(Vec[Tree[T]])` inside
`enum Tree[T]` is fine, while `Tree[opt(T)]` there would need
infinitely many instantiations and is rejected:

<!-- doc-test: expect-error "infinitely many instantiations" -->
```fastc
enum Nest[T] {
    Leaf(T),
    Deeper(Vec[Nest[opt(T)]]),
}

fn main() -> i32 {
    return 0;
}
```

The verifier models an instance's tag like any enum's, so
`@ensures(is(result, Maybe_Just))` is proven or disproved at V3 (its
report names the variant of the instance, `Maybe_i32_Just`).

### Importing an enum imports its variants

`use m::Event;` (or `use m::{Event, ...}`) also brings the variants
`Event_Added`, `Event_Removed`, ... into scope, so they are written as in
the module that declares them:

```fastc
mod inventory {
    pub enum Event {
        Added(i32),
        Removed,
    }
}

use inventory::{Event};

fn count(e: Event) -> i32 {
    match e {
        Event_Added(n) => {
            return n;
        }
        Event_Removed => {
            return 0;
        }
    }
}

fn main() -> i32 {
    if (count(Event_Added(4)) == 4) {
        return 0;
    }
    return 1;
}
```

The variants come in as a glob import would bring them: an item declared
under a variant's name, or an explicit import of that name, wins. Listing
the variants too (`use inventory::{Event, Event_Added};`, the 1.5
spelling) still works, and without any `use`, `inventory::Event_Added(4)`
names the variant by its path.

## Examples

### State Machine

```fastc
enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Error,
}

fn next_state(current: ConnectionState, event: i32) -> ConnectionState {
    switch (current) {
        case ConnectionState_Disconnected:
            if (event == 1) {
                return ConnectionState_Connecting;
            }
            return current;
        case ConnectionState_Connecting:
            if (event == 2) {
                return ConnectionState_Connected;
            }
            if (event == 3) {
                return ConnectionState_Error;
            }
            return current;
        case ConnectionState_Connected:
            if (event == 4) {
                return ConnectionState_Disconnected;
            }
            return current;
        default:
            return current;
    }
}
```

### Nested Structs

```fastc
struct Address {
    street: raw(u8),
    city: raw(u8),
    zip: i32,
}

struct Person {
    name: raw(u8),
    age: i32,
    address: Address,
}

fn create_person() -> Person {
    return Person {
        name: cstr("Alice"),
        age: 30,
        address: Address {
            street: cstr("123 Main St"),
            city: cstr("Springfield"),
            zip: 12345,
        },
    };
}
```

### Bit Flags

```fastc
struct Permissions {
    read: bool,
    write: bool,
    execute: bool,
}

fn can_access(perms: Permissions, need_write: bool) -> bool {
    if (need_write) {
        return perms.write;
    }
    return perms.read;
}
```

## Generated C Code

A FastC struct:

```fastc
struct Point {
    x: i32,
    y: i32,
}
```

Compiles to:

```c
typedef struct Point {
    int32_t x;
    int32_t y;
} Point;
```

A FastC enum:

```fastc
enum Color {
    Red,
    Green,
    Blue,
}
```

Compiles to:

```c
typedef enum Color {
    Color_Red,
    Color_Green,
    Color_Blue
} Color;
```

An enum with data is a tagged union with an explicit tag enum and one
constructor function per variant (the `fc_` names belong to the
compiler):

```fastc
enum Shape {
    Circle(i32),
    Rect(i32, i32),
    Empty,
}
```

```c
typedef enum fc_tag_Shape {
    fc_tag_Shape_Circle,
    fc_tag_Shape_Rect,
    fc_tag_Shape_Empty
} fc_tag_Shape;

typedef struct Shape {
    fc_tag_Shape tag;
    union {
        struct { int32_t _0; } Circle;
        struct { int32_t _0; int32_t _1; } Rect;
    } as;
} Shape;

Shape Shape_Rect(int32_t _0, int32_t _1) {
    return ((Shape){ .tag = fc_tag_Shape_Rect, .as.Rect._0 = _0, .as.Rect._1 = _1 });
}
```

A `match` becomes an `if` / `else if` chain on `tag`, reading the payload
of the arm's variant only.

## Best Practices

1. **Use structs for related data** - Group fields that belong together
2. **Use enums for fixed choices** - State machines, options, error codes;
   give a variant data when the choices carry different values, and
   `match` it so the compiler checks every case
3. **Use `@repr(C)` for FFI** - When interfacing with C code
4. **Keep structs small** - Large structs are expensive to copy
5. **Pass large structs by reference** - Use `ref(T)` or `mref(T)`
