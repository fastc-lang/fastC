# fastc-core

fastc-core is fastC's planned curated standard library: one package
per domain. Its status today:

1. **Six modules work in the v1.0 compiler's built-in prelude**:
   `cli`, `log`, `json`, `toml`, `http` and `time` (only `time::now`).
   Every fastC program can write `use cli::has_flag;` without installing
   anything.
2. **Since 1.1, `base64` and `uuid` are in the prelude
   too**, together with `base32` and `hex` (the rest of RFC 4648) and the
   rest of `time` (`now_ms`, `monotonic_ns`, `Duration`, ISO 8601). They
   are on `main` and ship with the next release; the v1.0 binary does not
   have them.
3. **Three modules are not implemented anywhere yet**:
   `crypto-primitives`, `regex` and `sqlite`. Their sections below
   describe the planned API. Planned for a 1.x release; track
   [fastC#65](https://github.com/fastc-lang/fastC/issues/65).
4. **The eleven `github.com/fastc-lang/fastc-core-<name>` repositories
   contain no code yet.** Each `src/lib.fc` is comments only, including
   at the `v0.1.0` tags, and that includes `fastc-core-base64` and
   `fastc-core-uuid`: their code is in the prelude, not in the
   repositories. The repositories will hold the standalone packages once
   the code moves out of the prelude and the vendor-consumption flow
   lands; that work is not scheduled yet.

Files, directories, the standard streams and child processes are
covered by the prelude's `fs`, `io` and `proc` modules; see
[Files, standard streams and processes](#files-standard-streams-and-processes-fs-io-proc).

!!! warning "Correction (2026-12-19)"
    Earlier versions of this page described all eleven packages as
    shipping with fastC v1.0, with the prelude as the implementation.
    That was true for six modules only, and only partly for `time`.
    `base64`, `uuid` and the rest of `time` were added to the prelude
    after 1.0, for 1.1.

## Package status

| Package | Purpose | Cap | Status |
|---|---|---|---|
| [`cli`](#cli) | argv access + flag parsing | none | Prelude |
| [`log`](#log) | structured leveled logging | none | Prelude |
| [`json`](#json) | JSON encode + integer-field decode | none | Prelude |
| [`toml`](#toml) | read-only flat-table TOML | none | Prelude |
| [`http`](#http) | HTTP/1.1 client | `CapNetConnect` | Prelude |
| [`time`](#time) | wall-clock + ISO 8601 | `CapTimeRead` for clocks | Prelude: `now` in 1.0; `now_ms`, `monotonic_ns`, `Duration`, ISO 8601 available in the prelude since 1.1 |
| [`base64`](#base64) | RFC 4648 encode/decode (also `base32`, `hex`) | none | Available in the prelude since 1.1 |
| [`uuid`](#uuid) | RFC 4122 v4 + parse/format | `CapRand` for v4 | Available in the prelude since 1.1 |
| [`crypto-primitives`](#crypto-primitives) | SHA-256, HMAC, constant-time compare | `CapRand` for `random_bytes` | **Not implemented yet** (planned) |
| [`regex`](#regex) | Thompson NFA, no backreferences | none | **Not implemented yet** (planned) |
| [`sqlite`](#sqlite) | FFI to libsqlite3 | `CapFsWrite` | **Not implemented yet** (planned) |

Five packages need, or are planned to need, no capability token: they
are pure data transforms or read-only views of process state. The other
six gate (or will gate) I/O through `Cap*` tokens minted in `main` via
`caps::init()`; see [Capabilities](capabilities.md) for the threading
rules.

## `cli`

Argv access and flag parsing.

```c
use cli::count;          // () -> i32
use cli::arg_at;         // (i: i32) -> raw(u8) — null when OOB
use cli::program_name;   // () -> raw(u8)

use cli::has_flag;       // (name: raw(u8)) -> bool
use cli::flag_value;     // (name: raw(u8)) -> raw(u8) — null if absent
use cli::flag_int;       // (name: raw(u8), fallback: i32) -> i32
use cli::is_null;        // (p: raw(u8)) -> bool
```

Two flag forms — `--name=value` and `--name value`. First match wins.

```c
use cli::flag_int;
use cli::has_flag;

fn main() -> i32 {
    let n: i32 = flag_int(cstr("count"), 1);
    if (has_flag(cstr("verbose"))) {
        // verbose path
    }
    return n;
}
```

Implementation: the compiler prelude. Repo (no code yet): <https://github.com/fastc-lang/fastc-core-cli>

## `log`

Structured leveled logging. Four levels (`debug` / `info` / `warn` /
`error`) plus `kv_*` helpers for typed key-value pairs.

```c
use log::debug;
use log::info;
use log::warn;
use log::error;
use log::kv_int;
use log::kv_str;
```

`kv_*` calls emit on the same line as the next level call:

```c
use log::info;
use log::kv_int;
use log::kv_str;

fn main() -> i32 {
    kv_str(cstr("user"), cstr("alice"));
    kv_int(cstr("requests"), 42);
    info(cstr("hourly stats"));
    return 0;
}
```

Produces `user="alice" requests=42 [INFO] hourly stats`.

All log functions allocate nothing — safe inside `@noalloc` regions.

Implementation: the compiler prelude. Repo (no code yet): <https://github.com/fastc-lang/fastc-core-log>

## `json`

A builder-style encoder plus a small decoder slice. The v1 decoder
covers the "pull an integer out of an HTTP response" case; a full
DOM ships when there's user demand for it.

```c
use json::new_builder;
use json::obj_start;
use json::obj_end;
use json::key;
use json::int_value;
use json::str_value;

use json::find_int;     // (text: raw(u8), key: raw(u8), fallback: i64) -> i64
```

Encoding:

```c
fn render() -> Str {
    let b: JsonBuilder = new_builder();
    obj_start(addrm(b));
        key(addrm(b), cstr("id"));   int_value(addrm(b), 42);
        key(addrm(b), cstr("name")); str_value(addrm(b), cstr("alice"));
    obj_end(addrm(b));
    return (deref(addr(b))).out;
}
```

Decoding (top-level integer field):

```c
let resp: raw(u8) = cstr("{\"id\": 42, \"count\": 7}");
let id: i64 = find_int(resp, cstr("id"), cast(i64, -1));
```

Implementation: the compiler prelude. Repo (no code yet): <https://github.com/fastc-lang/fastc-core-json>

## `toml`

Read-only flat-table parser scoped to the root table. Skips
`[section]` headers entirely. Honors `# ...` comments. The 80% case
is "pull a port or timeout out of `fastc.toml`-shaped config" — that
is what v1 covers.

```c
use toml::find_int;     // (text: raw(u8), key: raw(u8), fallback: i64) -> i64
use toml::find_bool;    // (text: raw(u8), key: raw(u8), fallback: bool) -> bool
```

```c
let cfg: raw(u8) = cstr("port = 8080\ndebug = true\n");
let port: i64 = find_int(cfg, cstr("port"), cast(i64, -1));     // 8080
let debug: bool = find_bool(cfg, cstr("debug"), false);          // true
```

Out of scope in v1: arrays of tables, inline tables, dotted-key
paths, date / time values, multi-line strings.

Implementation: the compiler prelude. Repo (no code yet): <https://github.com/fastc-lang/fastc-core-toml>

## `http`

HTTP/1.1 client. v1 covers `GET` and the status code; bodies,
headers, methods, redirects, and TLS land in follow-up slices.

```c
use http::get_status;
// (cap: ref(CapNetConnect), host: raw(u8), port: i32, path: raw(u8)) -> i32
```

Returns the 3-digit HTTP status or `-1` on any error.

```c
use http::get_status;
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let status: i32 = get_status(
        addr(bundle.net_connect),
        cstr("127.0.0.1"),
        8088,
        cstr("/"),
    );
    return status;
}
```

`CapNetConnect` is the wedge — a function without `c: ref(CapNetConnect)`
in its signature structurally cannot reach the network. The token is
minted only in `main` via `caps::init()`; library code never
fabricates it.

WASI: the runtime ships link-compatible stubs that return `-1` until
the `wasi:sockets` Preview 2 surface stabilizes.

Implementation: the compiler prelude. Repo (no code yet): <https://github.com/fastc-lang/fastc-core-http>

## `time`

Wall-clock time, a monotonic clock, a millisecond `Duration`, and
ISO 8601 (RFC 3339) formatting and parsing. `time::now` shipped in 1.0;
the rest is available in the prelude since 1.1
([fastC#72](https://github.com/fastc-lang/fastC/issues/72)).

```c
use time::now;            // (c: ref(CapTimeRead)) -> i64: epoch seconds
use time::now_ms;         // (c: ref(CapTimeRead)) -> i64: epoch milliseconds
use time::monotonic_ns;   // (c: ref(CapTimeRead)) -> u64: CLOCK_MONOTONIC

use time::format_iso8601; // (epoch_secs: i64) -> Str: "YYYY-MM-DDTHH:MM:SSZ"
use time::parse_iso8601;  // (s: ref(Str)) -> opt(i64): none on malformed input

// struct Duration { ms: i64 } is a prelude type, like Str.
use time::from_secs;      // (s: i64) -> Duration
use time::from_millis;    // (ms: i64) -> Duration
use time::as_secs;        // (d: Duration) -> i64, truncated toward zero
use time::as_millis;      // (d: Duration) -> i64
use time::duration_add;   // (a: Duration, b: Duration) -> Duration
use time::duration_sub;   // (a: Duration, b: Duration) -> Duration
use time::between;        // (start_ms: i64, end_ms: i64) -> Duration
```

The three clock reads need `ref(CapTimeRead)`: wall-clock reads are an
observable side channel. `now` and `now_ms` follow the system clock and
can go backwards when it is adjusted; `monotonic_ns` never goes
backwards within a process, so use it for elapsed time. Everything else
is pure: the calendar arithmetic is fastC (days-from-civil), not
`gmtime`.

```c
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let start: u64 = time::monotonic_ns(addr(bundle.time_read));
    let stamp: Str = time::format_iso8601(time::now(addr(bundle.time_read)));
    str::write_line(addr(stamp));                 // e.g. 2026-12-19T10:00:00Z

    let s: Str = str::from_cstr(cstr("2000-02-29T05:30:00+05:30"));
    if let t = unwrap_checked(time::parse_iso8601(addr(s))) {
        io::print_i64(t);                         // 951782400
    }
    let elapsed: u64 = (time::monotonic_ns(addr(bundle.time_read)) - start);
    discard(elapsed);
    return 0;
}
```

`format_iso8601` always writes UTC with a `Z` suffix and covers years
0000 to 9999; a `@requires` precondition traps outside that range.
`parse_iso8601` accepts exactly
`YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)` (`T` and `Z` may be
lower case). It checks the calendar (`2023-02-29` and `2100-02-29` are
rejected), drops a fractional part (rounding toward negative infinity),
and returns `none` for anything else.

Not supported: named time zones and local time, leap seconds
(`:60` is rejected because Unix time cannot represent it), ISO 8601
basic format (`20000101T000000Z`), week and ordinal dates, and calendar
arithmetic on `Duration` (months and years). `Duration` has no
associated-function syntax (`Duration::from_secs`) because fastC v1 has
no associated functions; use `time::from_secs`.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-time>

## `base64`

Available in the prelude since 1.1. RFC 4648 in full:
base64 (standard and URL-safe), base32 (standard and extended-hex) and
base16 (hex), as three prelude modules. The `fastc-core-base64`
repository does not contain this code yet
([fastc-core-base64#2](https://github.com/fastc-lang/fastc-core-base64/issues/2)).

Bytes go in as `ref(Vec[u8])` (a `Str` is a byte vector, so text is
`addr(s.data)`); encoders return a `Str`, decoders return
`opt(Vec[u8])`.

```c
use base64::encode;       // (data: ref(Vec[u8])) -> Str        standard, padded
use base64::decode;       // (s: ref(Str)) -> opt(Vec[u8])      padding required
use base64::encode_url;   // (data: ref(Vec[u8])) -> Str        URL-safe, no padding
use base64::decode_url;   // (s: ref(Str)) -> opt(Vec[u8])      padding optional
use base64::encoded_len;  // (n: usize) -> usize                4 * ((n + 2) / 3)

use base32::encode;       // padded;   encode_unpadded for the bare form
use base32::decode;       // padded or unpadded, upper case
use base32::encode_hex;   // RFC 4648 §7 alphabet; encode_hex_unpadded, decode_hex

use hex::encode;          // (data: ref(Vec[u8])) -> Str        lower case
use hex::encode_upper;    // (data: ref(Vec[u8])) -> Str        upper case (RFC alphabet)
use hex::decode;          // (s: ref(Str)) -> opt(Vec[u8])      either case
```

| Function pair | Alphabet | Padding |
|---|---|---|
| `base64::encode` / `decode` | §4 standard (`A-Za-z0-9+/`) | `=` emitted; required on decode |
| `base64::encode_url` / `decode_url` | §5 URL-safe (`A-Za-z0-9-_`) | none emitted; optional on decode |
| `base32::encode` / `decode` | §6 (`A-Z2-7`) | `=` emitted (`encode_unpadded`: none); optional on decode |
| `base32::encode_hex` / `decode_hex` | §7 (`0-9A-V`) | as base32 |
| `hex::encode` / `encode_upper` / `decode` | §8 (`0-9a-f`, `0-9A-F`) | none |

Since `base64::encode` and `hex::encode` share a name, import one of
them with `use` and call the other qualified, as below.

```c
use base64::encode;
use base64::decode;

fn main() -> i32 {
    let text: Str = str::from_cstr(cstr("fastC v1.0"));
    let s: Str = encode(addr(text.data));         // "ZmFzdEMgdjEuMA=="
    if let back = unwrap_checked(decode(addr(s))) {
        let h: Str = hex::encode(addr(back));     // "66617374432076312e30"
        str::write_line(addr(h));
    }
    return 0;
}
```

Decoders return `none` on any invalid input: bytes outside the alphabet
(including whitespace), misplaced or wrong-length padding, a truncated
final quantum, and non-zero trailing pad bits. Only the canonical
encoding is accepted (RFC 4648 §3.5), so `"Zh=="` is rejected while
`"Zg=="` decodes to `f`.

Contracts: the encoders carry `@ensures` clauses for the output length
(`base64::encode`: `result.data.len == 4 * ((n + 2) / 3)`; URL-safe,
base32 and hex have the matching formulas), with a `@requires` bound on
the input length that keeps the formula inside `usize` on 32-bit
targets. They are checked at run time. They are library obligations, so
they do not appear in your program's `discharge.json`.

Pure data transform — no capability token.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-base64>

## `uuid`

Available in the prelude since 1.1. RFC 4122 (now RFC 9562)
version 4 generation, plus parse and format. The `fastc-core-uuid`
repository does not contain this code yet.

```c
// struct Uuid { hi: u64, lo: u64 } is a prelude type: bytes 0..8 and
// 8..16 of the RFC layout, big-endian.

use uuid::v4;            // (c: ref(CapRand)) -> Uuid
use uuid::nil;           // () -> Uuid
use uuid::is_nil;        // (u: Uuid) -> bool
use uuid::equal;         // (a: Uuid, b: Uuid) -> bool (also `impl Eq for Uuid`)
use uuid::version;       // (u: Uuid) -> i32
use uuid::parse;         // (s: ref(Str)) -> opt(Uuid)
use uuid::format;        // (u: Uuid) -> Str — canonical lowercase 8-4-4-4-12
```

```c
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let u: Uuid = uuid::v4(addr(bundle.rand));
    let s: Str = uuid::format(u);                 // e.g. 3f0c...-....-4...-a...-...
    str::write_line(addr(s));
    if let back = unwrap_checked(uuid::parse(addr(s))) {
        return uuid::version(back);               // 4
    }
    return 0;
}
```

`v4` needs `ref(CapRand)`. Its 122 random bits come from the operating
system's secure random source through `rand::fill_bytes`:
`getrandom(2)` on Linux, `arc4random_buf(3)` on macOS and the BSDs,
`random_get` on WASI. If the platform has none, `v4` traps rather than
return a predictable value. It never uses the seedable `rand::next_u32`
stream, so `rand::seed` cannot make UUIDs repeat, and separate processes
get different UUIDs. It sets the version nibble to 4 and the variant
bits to `10`; both are `@ensures` clauses, checked at run time. `nil`,
`parse`, `format` and `version` are pure. `parse` accepts the 36-byte
`8-4-4-4-12` form in either case and rejects everything else (braces,
`urn:uuid:`, no hyphens, whitespace).

### Randomness behind `CapRand`

`mod rand` has two sources, both gated on `ref(CapRand)`:

```c
use rand::fill_bytes;     // (c: ref(CapRand), buf: rawm(u8), n: usize) -> void: OS entropy
use rand::random_bytes;   // (c: ref(CapRand), n: usize) -> Vec[u8]: OS entropy
use rand::next_u32;       // (c: ref(CapRand)) -> u32: seedable LCG
use rand::seed;           // (c: ref(CapRand), s: u32) -> void
```

`fill_bytes` and `random_bytes` read the OS source above, ignore
`seed`, and trap if there is no source. `next_u32` is a 32-bit LCG and
**is not cryptographically secure**: its outputs reveal its state.
Without a `seed` call it is seeded from OS entropy on first use, so
unseeded runs differ; after `seed(c, s)` it is reproducible, which is
what tests want. Use `next_u32` for simulations and sampling, and
`fill_bytes` for identifiers, tokens and keys. The OS entropy source
landed in 1.1; in 1.0, `next_u32` started from the same
fixed seed in every process.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-uuid>

## `crypto-primitives`

!!! warning "Not implemented yet"
    Planned for a 1.x release; track [fastC#65](https://github.com/fastc-lang/fastC/issues/65). Nothing below
    compiles today: there is no `crypto_primitives` module in the compiler or
    its prelude, and the package repository contains no code. This
    section documents the planned API.

SHA-256, HMAC, constant-time compare, secure random.

```c
use crypto_primitives::sha256;
//   (data: slice(u8)) -> arr(u8, 32)

use crypto_primitives::hmac_sha256;
//   (key: slice(u8), data: slice(u8)) -> arr(u8, 32)

use crypto_primitives::constant_time_compare;
//   (a: slice(u8), b: slice(u8)) -> bool

use crypto_primitives::random_bytes;
//   (cap: ref(CapRand), n: usize) -> Vec[u8]
```

```c
use crypto_primitives::sha256;
use crypto_primitives::constant_time_compare;

fn main() -> i32 {
    let msg: slice(u8) = b"hello, fastc";
    let a: arr(u8, 32) = sha256(msg);
    let b: arr(u8, 32) = sha256(msg);
    if (constant_time_compare(a[..], b[..])) {
        return 0;
    }
    return 1;
}
```

`sha256`, `hmac_sha256`, `constant_time_compare` are pure.
`random_bytes` needs `ref(CapRand)` — drawing entropy without it is
a compile-time error, not a runtime one.

These primitives are intended for general-purpose use inside fastC
programs. There is no implementation yet, and none will be independently
audited unless a release says so;
users with FIPS 140-3 or NIST-validation obligations should wrap a
vetted native library through fastC's FFI instead.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-crypto-primitives>

## `regex`

!!! warning "Not implemented yet"
    Planned for a 1.x release; track [fastC#65](https://github.com/fastc-lang/fastC/issues/65). Nothing below
    compiles today: there is no `regex` module in the compiler or
    its prelude, and the package repository contains no code. This
    section documents the planned API.

Thompson NFA. No backreferences. Linear-time guarantee
(`O(n * m)` in input and pattern), no catastrophic backtracking.

```c
use regex::Regex;          // opaque
use regex::Match;          // { start: usize, end: usize }
use regex::RegexError;

use regex::compile;        // (pattern: Str) -> res(Regex, RegexError)
use regex::match_one;      // (re: ref(Regex), text: Str) -> opt(Match)
use regex::match_all;      // (re: ref(Regex), text: Str) -> Vec[Match]
use regex::replace;        // (re: ref(Regex), text: Str, replacement: Str) -> Str
use regex::release;        // (re: Regex) -> void
```

Planned constructs: literals, `.`, `[a-z]`, `[^a-z]`, `^`, `$`,
`*`, `+`, `?`, `{n,m}`, `(...)`, `|`. Anything else will be a
`RegexError` from `compile`.

```c
use regex::compile;
use regex::match_all;
use regex::release;

fn main() -> i32 {
    let re: Regex = compile(cstr("[a-z]+"))?;
    let hits: Vec[Match] = match_all(ref(re), cstr("the quick brown fox"));
    release(re);
    return 0;
}
```

Backreferences are deliberately out of scope — they turn matching
into an NP-hard problem and are the source class behind every
production ReDoS incident. Code that genuinely needs them can call
PCRE through FFI and pay the variance explicitly.

Pure — no capability token.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-regex>

## `sqlite`

!!! warning "Not implemented yet"
    Planned for a 1.x release; track [fastC#65](https://github.com/fastc-lang/fastC/issues/65). Nothing below
    compiles today: there is no `sqlite` module in the compiler or
    its prelude, and the package repository contains no code. This
    section documents the planned API.

Planned: FFI to system libsqlite3, with the build driver passing
`-lsqlite3` when a module imports `sqlite::*`.

```c
use sqlite::Db;
use sqlite::Cursor;
use sqlite::Row;
use sqlite::SqliteError;

use sqlite::open;       // (path: Str, cap: ref(CapFsWrite)) -> res(Db, SqliteError)
use sqlite::exec;       // (db: ref(Db), sql: Str) -> res(i32, SqliteError)
use sqlite::query;      // (db: ref(Db), sql: Str) -> res(Cursor, SqliteError)
use sqlite::next;       // (cursor: mref(Cursor)) -> opt(Row)
use sqlite::get_int;    // (row: ref(Row), col: i32) -> i64
use sqlite::get_text;   // (row: ref(Row), col: i32) -> Str
use sqlite::close;      // (db: Db) -> void
```

```c
use sqlite::open;
use sqlite::exec;
use sqlite::query;
use sqlite::next;
use sqlite::get_text;
use sqlite::close;
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let db: Db = open(":memory:", addr(bundle.fs_write))?;
    exec(addr(db), "CREATE TABLE users (id INTEGER, name TEXT)")?;
    exec(addr(db), "INSERT INTO users VALUES (1, 'ada')")?;

    let mut cur: Cursor = query(addr(db), "SELECT id, name FROM users")?;
    loop {
        match next(mref(cur)) {
            Some(row) => { /* read row */ }
            None => break,
        }
    }
    close(db);
    return 0;
}
```

`open` requires `ref(CapFsWrite)` — never `CapFsRead`. SQLite writes
to a rollback journal even for read-only queries the moment a
transaction needs durability, so the cap gate trips at `open` to
match the engine's real I/O profile.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-sqlite>

## Files, standard streams and processes: `fs`, `io`, `proc`

These are prelude modules rather than separate fastc-core packages.
They were added on `main` after 1.1
([#66](https://github.com/fastc-lang/fastC/issues/66),
[#67](https://github.com/fastc-lang/fastC/issues/67),
[#73](https://github.com/fastc-lang/fastC/issues/73),
[#68](https://github.com/fastc-lang/fastC/issues/68)) and ship with the
next release; the 1.1 binary has only `fs::exists`, `fs::size_bytes`
and the `io` print and `read_int` functions.

| Module | Purpose | Cap |
|---|---|---|
| `fs` | whole-file read/write/append, directories, `stat`, rename | `CapFsRead` to read, `CapFsWrite` to create, change or remove |
| `io` | stdout, stdin (bytes, lines, all) and stderr | none: the standard streams are ambient |
| `proc` | run a program with an argv array, capture its stdout | `CapProcSpawn` |

### Errors: `opt` plus `last_error`

`res(T, E)` values cannot be inspected in fastC 1.x, so, like the
`base64` decoders, these functions return `opt(T)` (or `bool`) and keep
the reason for the last failure, errno-style, in `fs::last_error()` /
`proc::last_error()`. Every call sets it (to `FsError_Ok` /
`ProcError_Ok` on success), so read it straight after the call that
failed:

```c
enum FsError { Ok, NotFound, PermissionDenied, AlreadyExists, IsDirectory,
               NotDirectory, NotEmpty, TooLarge, InvalidPath, Unsupported, Other }
enum ProcError { Ok, NotFound, PermissionDenied, TooLarge, InvalidArgument,
                 Unsupported, Other }
```

Variants are spelled `FsError_NotFound` and so on (fastC enum syntax).
`fs::error_message(e)` and `proc::error_message(e)` return a C string;
the common fs errors use the POSIX `strerror` wording, so
`path: message` lines read like `perror` output. When `res` becomes
readable these functions will return `res(T, FsError)` /
`res(T, ProcError)`.

### `fs`

```c
use fs::read_bytes;      // (c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[u8])
use fs::read_bytes_max;  // (c: ref(CapFsRead), path: ref(Str), max: usize) -> opt(Vec[u8])
use fs::read_to_str;     // (c: ref(CapFsRead), path: ref(Str)) -> opt(Str)
use fs::read_limit;      // () -> usize: 67108864 (64 MiB)
use fs::write_bytes;     // (c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool
use fs::write_str;       // (c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool
use fs::append_bytes;    // (c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool
use fs::append_str;      // (c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool
use fs::list_dir;        // (c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[Str])
use fs::stat;            // (c: ref(CapFsRead), path: ref(Str)) -> opt(FileStat)
use fs::is_dir;          // (c: ref(CapFsRead), path: ref(Str)) -> bool
use fs::create_dir;      // (c: ref(CapFsWrite), path: ref(Str)) -> bool
use fs::remove_dir;      // (c: ref(CapFsWrite), path: ref(Str)) -> bool
use fs::remove_file;     // (c: ref(CapFsWrite), path: ref(Str)) -> bool
use fs::rename;          // (c: ref(CapFsWrite), from: ref(Str), to: ref(Str)) -> bool
use fs::last_error;      // () -> FsError
use fs::error_message;   // (e: FsError) -> raw(u8)
// struct FileStat { size: u64, kind: FileKind }
// enum FileKind { File, Dir, Symlink, Other }
```

- **Reads are bounded.** `read_bytes` and `read_to_str` refuse a file
  larger than `fs::read_limit()` (64 MiB) with `TooLarge` before
  allocating anything; `read_bytes_max` takes another limit.
- **Writes are all or nothing to the caller.** `write_*` creates or
  truncates, `append_*` creates or appends; both loop until every byte
  is written and return `true` only then. New files get mode 0666 and
  new directories 0777, minus the umask.
- **`list_dir`** returns entry names (not paths), sorted by byte value,
  without `.` and `..`, so output is the same on every platform.
- **`stat` does not follow symlinks** (`lstat`): a link is
  `FileKind_Symlink` with the link's own size. `is_dir` is false for a
  link to a directory. A directory walk built on these cannot loop
  through a link cycle or leave the tree it was given.
- **`remove_dir`** removes empty directories only (`NotEmpty`
  otherwise); there is no recursive remove.
- Paths are `ref(Str)`. A path containing a NUL byte fails with
  `InvalidPath` instead of being cut short at the NUL.
- The older `fs::exists` and `fs::size_bytes` keep their 1.0
  `raw(u8)` signatures.

```c
fn copy_file(rd: ref(CapFsRead), wr: ref(CapFsWrite), src: ref(Str), dst: ref(Str)) -> bool {
    if let data = unwrap_checked(fs::read_bytes(rd, src)) {
        return fs::write_bytes(wr, dst, addr(data));
    }
    io::eprint_str(src);
    io::eprint(cstr(": "));
    io::eprintln(fs::error_message(fs::last_error()));
    return false;
}
```

Examples: `examples/fs_cap_demo.fc` (copy a file) and
`examples/dir_walk_demo.fc` (walk a tree).

### `io`

```c
use io::read_byte;      // () -> i32: 0..255, or -1 at end of input
use io::read_line;      // () -> opt(Str): none at end of input
use io::read_all;       // () -> opt(Str): none past io::read_limit() (64 MiB)
use io::read_all_max;   // (max: usize) -> opt(Str)
use io::print_str;      // (s: ref(Str)) -> void: stdout, no newline
use io::eprint;         // (s: raw(u8)) -> void: stderr, no newline
use io::eprintln;       // (s: raw(u8)) -> void
use io::eprint_str;     // (s: ref(Str)) -> void
use io::eprintln_str;   // (s: ref(Str)) -> void
use io::eprint_i64;     // (n: i64) -> void
```

`read_line` strips the trailing `\n` or `\r\n`, returns a final line
that has no newline, and returns lines of any length whole. All stdin
readers share libc's buffered `stdin`, so they mix with `read_int`. None
of these takes a capability, consistent with `io::println`: see
[Capabilities](capabilities.md#standard-streams) for why. Example:
`examples/grep_lite.fc`.

### `proc`

```c
use proc::run;           // (c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> opt(ProcStatus)
use proc::output;        // (c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> opt(ProcOutput)
use proc::output_max;    // (..., max: usize) -> opt(ProcOutput)
use proc::output_limit;  // () -> usize: 67108864 (64 MiB)
use proc::success;       // (s: ProcStatus) -> bool
use proc::last_error;    // () -> ProcError
use proc::error_message; // (e: ProcError) -> raw(u8)
// struct ProcStatus { code: i32, signal: i32 }
// struct ProcOutput { status: ProcStatus, stdout: Str }
```

- **No shell.** The program and each argument are separate strings,
  passed to `posix_spawnp(3)` as an argv array. `"; rm -rf ~"` reaches
  the program as one literal argument. `program` is looked up on `PATH`
  like `execvp`; `args` excludes the program name.
- **Exit versus signal.** `signal` is 0 for a normal exit, and then
  `code` is the exit status; if a signal killed the child, `signal` is
  its number and `code` is -1. `success` is true only for exit status 0.
- **Output.** `run` inherits stdout; `output` captures it, up to
  `output_limit()` bytes (`output_max` for another limit). Past the
  limit the rest is read and discarded so the child is not blocked,
  and the call fails with `TooLarge` after the child exits. stdin and
  stderr are always inherited. Our own stdout and stderr are flushed
  before the child starts, so output stays in order.
- **Failures** to start: `NotFound`, `PermissionDenied`,
  `InvalidArgument` (a NUL byte inside the program name or an argument).
- **wasm32-wasi** cannot start processes; every call returns `none`
  with `ProcError_Unsupported`.
- Not yet: environment control, writing to the child's stdin,
  capturing stderr, timeouts.

Example: `examples/proc_demo.fc`.

## How to consume — today

In v1.0, the `cli`, `log`, `json`, `toml`, `http` and `time` modules
live in the prelude (for `time`, only `now`). Since 1.1
`base64`, `base32`, `hex`, `uuid` and the rest of `time` do too.
Imports just work:

```c
use cli::has_flag;
use log::info;
use json::find_int;
```

No `fastc.toml` entries. No lockfile churn. No `fastc add` step.
The compiler binary is the implementation. `crypto-primitives`,
`regex` and `sqlite` cannot be consumed today; `base64` and `uuid` need
a compiler built from `main` until 1.1 is released.

## How to consume — v1.1 vendor flow

Once the code moves into the package repositories ([fastC#65](https://github.com/fastc-lang/fastC/issues/65)) and the
`fastc add` consumption flow ships, `fastc.toml` will accept entries
like the following. The existing `v0.1.0` tags contain no code, so the
`rev` values below are placeholders for future releases:

```toml
[dependencies]
fastc-core-cli = { git = "https://github.com/fastc-lang/fastc-core-cli", rev = "v0.1.0", sha256 = "..." }
fastc-core-http = { git = "https://github.com/fastc-lang/fastc-core-http", rev = "v0.1.0", sha256 = "..." }
```

The `rev` pins a tag or commit; the `sha256` is the integrity
digest recorded in `fastc.lock` and re-verified on every build.
The goal is that the same `use cli::has_flag;` source compiles
against either the prelude-bundled implementation or the vendored
package without source changes.

## Why "one curated answer per domain"

fastC commits to one curated stdlib answer per domain instead of
an ecosystem with eleven competing JSON libraries. The reasoning
is concrete:

1. **Decision-load drops to zero.** A new fastC program needs a
   logger, a JSON encoder, a TOML config reader, and an HTTP
   client. The answer is `log`, `json`, `toml`, `http`. There is
   no shortlist to evaluate, no benchmark spreadsheet to maintain,
   no Reddit thread to read.
2. **LLM-write paths simplify.** When the model has one correct
   import for "encode JSON", code generation collapses
   to a single path. The error surface narrows from "did the model
   pick the right crate" to "did the model pick the right
   function".
3. **Capability audits stay feasible.** Every fastc-core package
   declares its `Cap*` requirements up front in this table.
   Auditing the I/O surface of a fastC program is a finite,
   tractable task; auditing the I/O surface of a Cargo dependency
   tree is not.

The trade-off is real — a domain whose 80% case isn't covered by
the v1 surface (JSON streaming, regex backreferences, TLS) needs a
follow-up package or an FFI call. The curated set is the floor, not
the ceiling.

## Cross-links

- [Capabilities](capabilities.md) — `CapNetConnect`, `CapTimeRead`,
  `CapFsWrite`, `CapRand` and the fabrication-check rules
- [Modules](modules.md) — `use mod::item;` imports and the v1.3
  header surface
- CLI: [`fastc add`](../cli/add.md) — the vendor consumption flow
- CLI: [`fastc lock`](../cli/lock.md) — `fastc.lock` integrity surface
