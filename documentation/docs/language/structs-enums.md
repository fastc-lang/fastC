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
    let area: i32 = rect.width * rect.height;

    // Modifying fields
    p.x = 10;
    rect.origin.y = 20;
    return (area - 5000) + (x_coord - 10);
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

Enum variants cannot carry data. A variant such as `Text(i32)` is an
error: there is no syntax to construct or match one (before 1.4 the
parser accepted it and the generated C did not compile,
[#172](https://github.com/fastc-lang/fastC/issues/172)). Use unit enums,
and `opt(T)` / `res(T, E)` or a struct with a tag field for data.
Data-carrying variants would be a language change, through an
[RFC](https://github.com/fastc-lang/fastC/tree/main/docs/rfcs).

<!-- doc-test: expect-error "variant `Text` of enum `Message` carries data" -->
```fastc
enum Message {
    Text(i32),
    Empty,
}

fn main() -> i32 {
    return 0;
}
```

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

## Best Practices

1. **Use structs for related data** - Group fields that belong together
2. **Use enums for fixed choices** - State machines, options, error codes
3. **Use `@repr(C)` for FFI** - When interfacing with C code
4. **Keep structs small** - Large structs are expensive to copy
5. **Pass large structs by reference** - Use `ref(T)` or `mref(T)`
