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
   shipped in the 1.1 release; the v1.0 binary does not have them.
3. **Since 1.2, `crypto-primitives` (as `mod crypto`) and
   `regex` are in the prelude too.** They are on `main` and ship with
   the next release; the 1.1 binary does not have them.
4. **`sqlite` is not implemented anywhere yet.** Its section below
   describes the planned API. Planned for a 1.x release; track
   [fastC#65](https://github.com/fastc-lang/fastC/issues/65).
5. **The eleven `github.com/fastc-lang/fastc-core-<name>` repositories
   contain no code yet.** Each `src/lib.fc` is comments only, including
   at the `v0.1.0` tags, and that includes `fastc-core-base64`,
   `fastc-core-uuid`, `fastc-core-crypto-primitives` and
   `fastc-core-regex`: their code is in the prelude, not in the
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
| [`crypto-primitives`](#crypto-primitives) | SHA-256, HMAC-SHA-256, constant-time compare, secure random | `CapRand` for `random_bytes` | Available in the prelude since 1.2, as `mod crypto`; not audited |
| [`regex`](#regex) | Thompson NFA, linear time, no backreferences | none | Available in the prelude since 1.2 |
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

Available in the prelude since 1.2 as `mod crypto`:
SHA-256 (FIPS 180-4), HMAC-SHA-256 (RFC 2104), a constant-time
comparison and secure random bytes. The `fastc-core-crypto-primitives`
repository does not contain this code yet.

!!! danger "Security note"
    This code is **not audited** and not certified (no FIPS 140-3, no
    NIST CAVP validation). It passes the published test vectors (NIST
    SHA-256 examples, RFC 4231 HMAC test cases 1 to 7), but its
    side-channel resistance is best effort only (see *Constant time*
    below). For production secrets (keys, password hashing, tokens that
    guard money or personal data) call libsodium, or another vetted
    library, through fastC's [FFI](../c-interop/calling-c.md). There is no
    password hashing (use Argon2id from libsodium) and no encryption.

Bytes go in as `ref(Vec[u8])`, as for `base64` (a `Str` is a byte
vector, so text is `addr(s.data)`). Digests and tags come back as a
fresh 32-byte `Vec[u8]` that the caller owns.

```c
use crypto::sha256;                 // (data: ref(Vec[u8])) -> Vec[u8], 32 bytes
use crypto::hmac_sha256;            // (key: ref(Vec[u8]), data: ref(Vec[u8])) -> Vec[u8], 32 bytes
use crypto::constant_time_compare;  // (a: ref(Vec[u8]), b: ref(Vec[u8])) -> bool
use crypto::random_bytes;           // (c: ref(CapRand), n: usize) -> Vec[u8]

// Streaming SHA-256 for data that arrives in pieces:
use crypto::Sha256;                 // opaque state
use crypto::sha256_new;             // () -> Sha256
use crypto::sha256_update;          // (ctx: mref(Sha256), data: ref(Vec[u8])) -> void
use crypto::sha256_finish;          // (ctx: mref(Sha256)) -> Vec[u8]; frees the state
```

```c
use crypto::Sha256;

fn main() -> i32 {
    let bundle: Caps = caps::init();
    let msg: Str = str::from_cstr(cstr("abc"));
    let d: Vec[u8] = crypto::sha256(addr(msg.data));
    let h: Str = hex::encode(addr(d));
    str::write_line(addr(h));    // ba7816bf...f20015ad

    // A fresh 32-byte key from the OS, and a tag over the message.
    let key: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 32));
    let tag: Vec[u8] = crypto::hmac_sha256(addr(key), addr(msg.data));

    // Verify a tag received from elsewhere without leaking, through
    // timing, how many leading bytes were right.
    let again: Vec[u8] = crypto::hmac_sha256(addr(key), addr(msg.data));
    if (!crypto::constant_time_compare(addr(tag), addr(again))) {
        return 1;
    }

    // The same digest, streamed.
    let ctx: Sha256 = crypto::sha256_new();
    let part1: Str = str::from_cstr(cstr("a"));
    let part2: Str = str::from_cstr(cstr("bc"));
    crypto::sha256_update(addrm(ctx), addr(part1.data));
    crypto::sha256_update(addrm(ctx), addr(part2.data));
    let d2: Vec[u8] = crypto::sha256_finish(addrm(ctx));
    if (!crypto::constant_time_compare(addr(d), addr(d2))) {
        return 2;
    }
    return 0;
}
```

`sha256`, `hmac_sha256`, `constant_time_compare` and the streaming
functions are pure. `random_bytes` needs `ref(CapRand)` and reads the
operating system's secure source through `rand::fill_bytes`
(`getrandom(2)`, `arc4random_buf(3)`, WASI `random_get`); it traps
rather than return predictable bytes if there is none, and it never
uses the seedable `rand::next_u32` stream.

HMAC keys longer than the 64-byte block are hashed first, as RFC 2104
says. A `Sha256` is used once: `sha256_finish` returns the digest and
frees the state.

**Contracts.** `sha256`, `sha256_finish` and `hmac_sha256` carry
`@ensures(result.len == 32)`, `random_bytes` carries
`@ensures(result.len == n)`, and `sha256_update` has a `@requires` that
keeps the total message under 2^61 bytes (FIPS 180-4's 2^64-bit
limit). They are checked at run time and, as library obligations, do
not appear in your program's `discharge.json`.

**Constant time.** `constant_time_compare` visits every byte position
up to the longer length, ORs the differences into an accumulator and
tests it once at the end. Its only branches compare the loop index with
the two lengths, so its running time depends on the lengths (treated as
public) and not on the contents or on where the first difference is.
The generated C has no early exit (a test checks it), and the code gcc
and clang produce at `-O2` on x86-64 and AArch64 was inspected: the
loop's branches are on the index only. But C compilers are free, in
principle, to turn branch-free C into branching machine code, and a
future compiler or an unusual target could. Treat it as a strong
default, not a guarantee. Likewise, `hmac_sha256` and `sha256_finish`
overwrite their key-derived buffers before freeing them, but a C
compiler may remove those stores. SHA-256 itself uses no secret-indexed
tables.

Repo (no code yet): <https://github.com/fastc-lang/fastc-core-crypto-primitives>

## `regex`

Available in the prelude since 1.2. A Thompson-NFA
engine run as a Pike VM: every NFA state is tracked at once, so there
is no backtracking. The `fastc-core-regex` repository does not contain
this code yet.

```c
use regex::Regex;          // a compiled pattern
use regex::Match;          // struct Match { start: usize, end: usize }, end exclusive
use regex::RegexError;     // struct RegexError { code: i32, pos: usize }

use regex::compile;        // (pattern: ref(Str)) -> opt(Regex)
use regex::check;          // (pattern: ref(Str)) -> RegexError; code 0 when valid
use regex::error_message;  // (e: RegexError) -> raw(u8)
use regex::is_match;       // (re: ref(Regex), text: ref(Str)) -> bool
use regex::find;           // (re: ref(Regex), text: ref(Str)) -> opt(Match)
use regex::find_at;        // (re: ref(Regex), text: ref(Str), start: usize) -> opt(Match)
use regex::find_all;       // (re: ref(Regex), text: ref(Str)) -> Vec[Match]
use regex::release;        // (re: mref(Regex)) -> void
```

```c
use regex::Regex;
use regex::Match;
use regex::RegexError;

fn main() -> i32 {
    let pat: Str = str::from_cstr(cstr("[a-z]+@[a-z]+\\.[a-z]+"));
    let text: Str = str::from_cstr(cstr("mail bob@example.com or eve@test.org"));
    if let re = unwrap_checked(regex::compile(addr(pat))) {
        if let m = unwrap_checked(regex::find(addr(re), addr(text))) {
            io::print_int(cast(i32, m.start));   // 5
            io::put_char(10);
        }
        let all: Vec[Match] = regex::find_all(addr(re), addr(text));
        io::print_int(cast(i32, all.len));       // 2
        io::put_char(10);
        vec::release(addrm(all));
        regex::release(addrm(re));
    }

    let bad: Str = str::from_cstr(cstr("(ab"));
    let e: RegexError = regex::check(addr(bad));
    io::println(regex::error_message(e));        // missing ')'
    return 0;
}
```

`compile` returns `none` for an invalid pattern, and `check` gives the
reason and the byte offset. (A `res(Regex, RegexError)` result, as the
package README planned, is not usable in fastC v1: `res` values cannot
be inspected yet.)

### Supported syntax

Patterns and texts are bytes: one byte is one character, and there is
no Unicode awareness.

| Construct | Meaning |
|---|---|
| `c` | A literal byte: any byte not listed below |
| `.` | Any byte except `\n` |
| `[abc]`, `[a-z]` | A byte in the set. `]` right after `[` or `[^` and `-` first or last are literal; `\` escapes |
| `[^abc]` | A byte not in the set (this does match `\n`) |
| `^` | Start of the text (not of a line) |
| `$` | End of the text (not before a final `\n`, unlike Python's `$`) |
| `x*`, `x+`, `x?` | Zero or more, one or more, zero or one; greedy |
| `xy` | Concatenation |
| `x\|y` | Alternation; the left alternative is preferred |
| `(x)` | Grouping (no capture groups are reported) |
| `\n` `\t` `\r` `\f` `\v` | Newline, tab, carriage return, form feed, vertical tab |
| `\` + any other byte that is not an ASCII letter or digit | That byte literally: `\.`, `\*`, `\\`, `\(`, `\[`, `\{`, ... |

Everything else is a compile error (`RegexError.code` in brackets):
an unbalanced `)` [1] or `(` [2], a quantifier with nothing to repeat
(`*a`, `(*a)`, `a|*b`, `^*`) [3], a quantifier after a quantifier
(`a**`, and the lazy and possessive forms `a*?`, `a*+`) [4], an
unterminated `[` (including `[]`) [5], a reversed range `[z-a]` [6], `\`
before any other letter or digit (`\d`, `\w`, `\s`, `\b`, backreferences
`\1`) or at the end of the pattern [7], `{` or `}` (bounded repetition
`{n,m}` is not supported; write `\{` for the byte) [8], groups nested
more than 256 deep [9], and patterns over 16 MiB [10].

### Which match, and how fast

`find` reports what Python's `re.search` reports: the leftmost match,
and among matches starting there, the one a backtracking engine finds
first (greedy quantifiers, left alternative first). `find_all` returns
non-overlapping matches left to right with Python 3.7+ `re.finditer`'s
handling of empty matches. `find_at` starts the search at a byte offset;
`^` still means offset 0, as in Python's `pattern.search(text, pos)`.

The test suite checks 2 194 pattern and text pairs against Python's
`re` (`crates/fastc/tests/data/regex_cases.txt`, generated by
`scripts/gen_regex_cases.py`). There is one known kind of difference:
when a repeated group can match the empty string, the **end** of a
match can differ from Python's, e.g. `(a*|b)*` on `"ab"` matches `0..2`
here and `0..1` in Python. Whether there is a match, and where the
leftmost match starts, always agree. (A random differential run of
20 000 cases found 8 such differences, all of this shape.)

`compile` is linear in the pattern length, apart from groups nested
deeply under quantifiers, and the program has at most about two
instructions per pattern byte. `is_match`, `find` and `find_at` take
O(n × m) time for an n-byte text and an m-instruction program, whatever
the pattern and text: there is no catastrophic backtracking. For
example, `(a*)*b`, `(a+)+b` and `(a|a)*b` against ten million `a`s take
about half a second each; Python's `re` needs over a second for
`(a*)*b` on 22 `a`s, and each extra `a` roughly doubles that. Memory is
O(m) per search. `find_all` runs one search per match, so like other
linear-time engines' iterators its worst case over all matches is
O(n² × m).

Backreferences are deliberately out of scope: they make matching
NP-hard and are the cause of most ReDoS incidents. Code that needs
them can call PCRE through FFI and accept the cost explicitly.

Pure: no capability token.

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
They were added in 1.2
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

### Errors: `res`, or `opt` plus `last_error`

These functions return `opt(T)` (or `bool`) and keep the reason for the
last failure, errno-style, in `fs::last_error()` / `proc::last_error()`.
Every call sets it (to `FsError_Ok` / `ProcError_Ok` on success), so
read it straight after the call that failed.

Since 1.3 (unreleased), the calls that return a value also have a `_res`
variant that returns `res(T, FsError)` / `res(T, ProcError)`, so the
error travels with the result (see [Results](results.md)):
`fs::read_bytes_res`, `fs::read_to_str_res`, `fs::stat_res`,
`fs::list_dir_res`, `proc::run_res` and `proc::output_res`. The
`bool`-returning calls keep `last_error()`.

```c
if let ok(text) = fs::read_to_str_res(addr(caps.fs_read), addr(path)) {
    // use text, then str::dispose(addrm(text))
} else err(e) {
    io::eprintln(fs::error_message(e));
}
```

The error enums:

```c
enum FsError { Ok, NotFound, PermissionDenied, AlreadyExists, IsDirectory,
               NotDirectory, NotEmpty, TooLarge, InvalidPath, Unsupported, Other }
enum ProcError { Ok, NotFound, PermissionDenied, TooLarge, InvalidArgument,
                 Unsupported, Other }
```

Variants are spelled `FsError_NotFound` and so on (fastC enum syntax).
`fs::error_message(e)` and `proc::error_message(e)` return a C string;
the common fs errors use the POSIX `strerror` wording, so
`path: message` lines read like `perror` output.

### `fs`

```c
use fs::read_bytes;      // (c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[u8])
use fs::read_bytes_max;  // (c: ref(CapFsRead), path: ref(Str), max: usize) -> opt(Vec[u8])
use fs::read_to_str;     // (c: ref(CapFsRead), path: ref(Str)) -> opt(Str)
use fs::read_bytes_res;  // (c: ref(CapFsRead), path: ref(Str)) -> res(Vec[u8], FsError), since 1.3
use fs::read_to_str_res; // (c: ref(CapFsRead), path: ref(Str)) -> res(Str, FsError), since 1.3
use fs::read_limit;      // () -> usize: 67108864 (64 MiB)
use fs::write_bytes;     // (c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool
use fs::write_str;       // (c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool
use fs::append_bytes;    // (c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool
use fs::append_str;      // (c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool
use fs::list_dir;        // (c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[Str])
use fs::list_dir_res;    // (c: ref(CapFsRead), path: ref(Str)) -> res(Vec[Str], FsError), since 1.3
use fs::stat;            // (c: ref(CapFsRead), path: ref(Str)) -> opt(FileStat)
use fs::stat_res;        // (c: ref(CapFsRead), path: ref(Str)) -> res(FileStat, FsError), since 1.3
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
use proc::run_res;       // (c, program, args) -> res(ProcStatus, ProcError), since 1.3
use proc::output_res;    // (c, program, args) -> res(ProcOutput, ProcError), since 1.3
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
`base64`, `base32`, `hex`, `uuid` and the rest of `time` do too, and
since 1.2 `crypto` and `regex`.
Imports just work:

```c
use cli::has_flag;
use log::info;
use json::find_int;
```

No `fastc.toml` entries. No lockfile churn. No `fastc add` step.
The compiler binary is the implementation. `sqlite` cannot be
consumed today; `crypto` and `regex` need a compiler built from `main`
until 1.2 is released.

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
