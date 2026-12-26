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
   `regex` are in the prelude too.** They shipped in the 1.2 release;
   the 1.1 binary does not have them.
4. **Since 1.5, `csv` (RFC 4180) and `net` (a blocking
   TCP server and client) are in the prelude too.** No released binary
   has them yet. `csv` has a facade package,
   [`packages/csv`](https://github.com/fastc-lang/fastc-core/tree/main/packages/csv)
   (it needs fastC 1.5); `net` has no package yet.
5. **Since 1.5, `hashset` and `deque` are prelude
   modules too**, and `str` and `vec` gained integer formatting and
   parsing and in-place editing; see
   [`vec`, `hashmap` and `str`](#vec-hashmap-and-str). They are not in
   any released binary yet.
6. **`sqlite` is a package, not a prelude module.**
   [`packages/sqlite`](https://github.com/fastc-lang/fastc-core/tree/main/packages/sqlite)
   holds FFI bindings to the system libsqlite3 with a contract-checked
   safe layer; add it with `fastc add` (see [`sqlite`](#sqlite)).
7. **The twelve packages live in one repository,
   [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core),
   one per directory (`packages/<name>/`), and each contains code**
   (0.2.0). Until December 2026 each was its own
   `fastc-lang/fastc-core-<name>` repository; their history moved with
   them. For the eleven prelude modules
   the package is a facade: `src/lib.fc` re-exports the prelude module,
   wrapping the functions that take a capability so `fastc add` reports
   it, and adds no implementation of its own. Moving the
   implementations out of the prelude into the packages is tracked
   in [fastC#65](https://github.com/fastc-lang/fastC/issues/65). Up to
   and including `v0.1.0`, every package's `src/lib.fc` was comments
   only. The repository's CI fails if a package's `src/lib.fc` has no
   code, and builds each package's example with the latest fastC
   release and with fastC main through `fastc new` + `fastc add`.

### Using a package

A facade and the prelude run the same code; the package adds a pinned
commit and sha256 in `fastc.lock` and shows its capabilities when you
add it. A package is a directory of the `fastc-core` repository, so you
name the directory with `--path` (or as a URL fragment); `fastc.lock`
records the repository commit, the directory (`subdir`) and the sha256
of that directory only:

```bash
fastc add https://github.com/fastc-lang/fastc-core --path packages/json
fastc add https://github.com/fastc-lang/fastc-core#packages/json   # the same
```

Adding a package from a directory of a repository is supported since 1.6
(see [`fastc add`](../cli/add.md)). With
fastC 1.5 or earlier, clone the repository and use a path dependency,
pinned by your checkout rather than by `fastc.lock`:

```toml
[dependencies]
fastc-core-json = { path = "../fastc-core/packages/json" }
```

```text
mod fastc_core_json;
use fastc_core_json::find_int;
```

On fastC 1.3, pass `--name`: a module name cannot contain `-`, so the
default dependency name `fastc-core-json` cannot be imported. From 1.4,
a hyphenated dependency name is imported with underscores
(`mod fastc_core_json;`) and `--name` is optional. Do not name a facade
dependency after its prelude module (`--name json`): that is a
`redefinition of 'json'` error.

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

See the [generated package index](../ecosystem/packages.md) for versions,
capabilities, audit status and links to the pinned sources. [`net`](#net)
ships in the prelude only.

Of the twelve packages, seven need no capability token: they are pure
data transforms or read-only views of process state. The other five gate I/O through
`Cap*` tokens minted in `main` via `caps::init()`; see [Capabilities](capabilities.md) for the threading
rules. Of the two prelude modules added in 1.5, `csv` needs no
capability and `net` needs `CapNetListen` or `CapNetConnect`.

## `cli`

Argv access and flag parsing.

```fastc
use cli::count;          // () -> i32
use cli::arg_at;         // (i: i32) -> raw(u8) — null when OOB
use cli::program_name;   // () -> raw(u8)

use cli::has_flag;       // (name: raw(u8)) -> bool
use cli::flag_value;     // (name: raw(u8)) -> raw(u8) — null if absent
use cli::flag_int;       // (name: raw(u8), fallback: i32) -> i32
use cli::is_null;        // (p: raw(u8)) -> bool
```

Two flag forms — `--name=value` and `--name value`. First match wins.

```fastc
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/cli>

## `log`

Structured leveled logging. Four levels (`debug` / `info` / `warn` /
`error`) plus `kv_*` helpers for typed key-value pairs.

```fastc
use log::debug;
use log::info;
use log::warn;
use log::error;
use log::kv_int;
use log::kv_str;
```

`kv_*` calls emit on the same line as the next level call:

```fastc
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/log>

## `json`

A builder-style encoder plus a small decoder slice. The v1 decoder
covers the "pull an integer out of an HTTP response" case; a full
DOM ships when there's user demand for it.

Encoding with the builder, and decoding a top-level integer field with
`find_int(text, key, fallback)`:

<!-- doc-test: run-stdout -->
```fastc
use json::new_builder;
use json::obj_start;
use json::obj_end;
use json::key;
use json::int_value;
use json::str_value;
use json::find_int;     // (text: raw(u8), key: raw(u8), fallback: i64) -> i64

fn render() -> Str {
    let b: JsonBuilder = new_builder();
    obj_start(addrm(b));
        key(addrm(b), cstr("id"));   int_value(addrm(b), 42);
        key(addrm(b), cstr("name")); str_value(addrm(b), cstr("alice"));
    obj_end(addrm(b));
    return b.out;
}

fn main() -> i32 {
    let s: Str = render();
    str::write_line(addr(s));
    let resp: raw(u8) = cstr("{\"id\": 42, \"count\": 7}");
    let id: i64 = find_int(resp, cstr("id"), cast(i64, -1));
    io::print_i64(id);
    return 0;
}
```

```text
{"id":42,"name":"alice"}
42
```

`fastc doc json` lists the rest of the module.

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/json>

## `toml`

Read-only flat-table parser scoped to the root table. Skips
`[section]` headers entirely. Honors `# ...` comments. The 80% case
is "pull a port or timeout out of `fastc.toml`-shaped config" — that
is what v1 covers.

<!-- doc-test: fragment -->
```fastc
use toml::find_int;     // (text: raw(u8), key: raw(u8), fallback: i64) -> i64
use toml::find_bool;    // (text: raw(u8), key: raw(u8), fallback: bool) -> bool

let cfg: raw(u8) = cstr("port = 8080\ndebug = true\n");
let port: i64 = find_int(cfg, cstr("port"), cast(i64, -1));     // 8080
let debug: bool = find_bool(cfg, cstr("debug"), false);          // true
```

Out of scope in v1: arrays of tables, inline tables, dotted-key
paths, date / time values, multi-line strings.

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/toml>

## `http`

HTTP/1.1 client. v1 covers `GET` and the status code; bodies,
headers, methods, redirects, and TLS land in follow-up slices.

```fastc
use http::get_status;
// (cap: ref(CapNetConnect), host: raw(u8), port: i32, path: raw(u8)) -> i32
```

Returns the 3-digit HTTP status or `-1` on any error.

```fastc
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/http>

## `net`

Since 1.5, [fastC#69](https://github.com/fastc-lang/fastC/issues/69).
Blocking TCP: a server behind `CapNetListen` and a client behind
`CapNetConnect`. Errors are `res(T, NetError)`.

```fastc
use net::listen_tcp;     // (c: ref(CapNetListen), host: ref(Str), port: u16) -> res(TcpListener, NetError)
use net::local_port;     // (l: ref(TcpListener)) -> res(u16, NetError): the port, also after binding port 0
use net::accept;         // (l: ref(TcpListener)) -> res(TcpConn, NetError): waits for a client
use net::connect_tcp;    // (c: ref(CapNetConnect), host: ref(Str), port: u16) -> res(TcpConn, NetError)
use net::send;           // (c: ref(TcpConn), data: ref(Str)) -> res(usize, NetError): all of data
use net::recv;           // (c: ref(TcpConn), max: usize) -> res(Str, NetError): empty when the peer closed
use net::close;          // (c: mref(TcpConn)) -> void
use net::close_listener; // (l: mref(TcpListener)) -> void
use net::error_message;  // (e: NetError) -> raw(u8)
// struct TcpListener { handle: i64 }    struct TcpConn { handle: i64 }
// enum NetError { Ok, AddrInUse, AddrNotAvailable, PermissionDenied, InvalidAddress,
//                 ConnectionRefused, ConnectionReset, TimedOut, InvalidHandle, Unsupported, Other }
```

A server and a client in one program, over loopback:

<!-- doc-test: run-stdout -->
```fastc
fn main() -> i32 {
    let caps: Caps = caps::init();
    let host: Str = str::from_cstr(cstr("127.0.0.1"));
    if let ok(l) = net::listen_tcp(addr(caps.net_listen), addr(host), cast(u16, 0)) {
        let port: u16 = unwrap_or(net::local_port(addr(l)), cast(u16, 0));
        if let ok(client) = net::connect_tcp(addr(caps.net_connect), addr(host), port) {
            let msg: Str = str::from_cstr(cstr("ping"));
            discard(net::send(addr(client), addr(msg)));
            if let ok(server_side) = net::accept(addr(l)) {
                if let ok(got) = net::recv(addr(server_side), cast(usize, 64)) {
                    str::write_line(addr(got));
                    str::dispose(addrm(got));
                }
                net::close(addrm(server_side));
            }
            net::close(addrm(client));
            str::dispose(addrm(msg));
        }
        net::close_listener(addrm(l));
    } else err(e) {
        io::eprintln(net::error_message(e));
    }
    str::dispose(addrm(host));
    return 0;
}
```

```text
ping
```

- **Hosts.** `127.0.0.1` or `::1` for this machine only, `0.0.0.0` for
  every IPv4 interface, `::` for every interface: an IPv6 listener is
  dual-stack (it accepts IPv4 clients too) on every platform. A name is
  resolved; `connect_tcp` tries each address in turn. An empty host, or
  one containing a NUL byte, is `InvalidAddress`.
- **Ports.** Port 0 picks a free port; `local_port` reads it back.
  Listeners set `SO_REUSEADDR` on POSIX, so a restarted server can bind
  its port while old connections are in `TIME_WAIT`. On Windows they set
  `SO_EXCLUSIVEADDRUSE` instead, because there `SO_REUSEADDR` would let
  another program bind the same port and take its connections.
- **Handles, not capabilities.** `accept`, `send`, `recv` and `close`
  take the handle: holding a `TcpConn` is the permission to use that one
  socket. Only `mod net` can construct a `TcpListener` or `TcpConn` (the
  capability lint rejects the literal elsewhere), so a function you hand
  a connection cannot open another one. `close` sets the handle to -1,
  closing twice is harmless, and using a closed handle is
  `InvalidHandle`.
- **`send`** writes every byte or fails; a peer that has gone away is
  `ConnectionReset`, never `SIGPIPE`. **`recv`** returns what one read
  got, at most `max` bytes, so a message can arrive in pieces; `max`
  must be 1 to `net::recv_limit()` (16 MiB), a `@requires`.
- Blocking only: no timeouts, no non-blocking mode, no UDP and no TLS.
  Async I/O is roadmap stage 2.3.
- **wasm32-wasi** has no sockets: every call fails with
  `NetError_Unsupported`.

`caps.json` lists `CapNetListen` only for the functions that take it;
in `examples/tcp_echo_server.fc` that is `serve`, not the `echo`
function that talks to a client. Example: `examples/tcp_echo_server.fc`.

Implementation: the compiler prelude. There is no package yet.

## `time`

Wall-clock time, a monotonic clock, a millisecond `Duration`, and
ISO 8601 (RFC 3339) formatting and parsing. `time::now` shipped in 1.0;
the rest is available in the prelude since 1.1
([fastC#72](https://github.com/fastc-lang/fastC/issues/72)).

```fastc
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

```fastc
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let start: u64 = time::monotonic_ns(addr(bundle.time_read));
    let now: i64 = time::now(addr(bundle.time_read));
    if ((now < cast(i64, -62167219200)) || (now > cast(i64, 253402300799))) {
        return 1;
    }
    let stamp: Str = time::format_iso8601(now);
    str::write_line(addr(stamp));                 // e.g. 2026-12-19T10:00:00Z
    str::dispose(addrm(stamp));

    let s: Str = str::from_cstr(cstr("2000-02-29T05:30:00+05:30"));
    if let some(t) = time::parse_iso8601(addr(s)) {
        io::print_i64(t);                         // 951782400
    }
    str::dispose(addrm(s));
    let end: u64 = time::monotonic_ns(addr(bundle.time_read));
    if (end < start) {
        return 1;
    }
    let elapsed: u64 = (end - start);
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/time>

## `base64`

Available in the prelude since 1.1. RFC 4648 in full:
base64 (standard and URL-safe), base32 (standard and extended-hex) and
base16 (hex), as three prelude modules.
The `fastc-core-base64` package re-exports `base64` and wraps `base32`
and `hex` with `base32_` and `hex_` prefixes, since the three modules
share function names.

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

```fastc
use base64::encode;
use base64::decode;

fn print_hex(data: ref(Vec[u8])) -> i32 {
    if (deref(data).len > cast(usize, 2147483647)) {
        return 1;
    }
    let h: Str = hex::encode(data);     // "66617374432076312e30"
    str::write_line(addr(h));
    str::dispose(addrm(h));
    return 0;
}

fn decode_hex(s: ref(Str)) -> i32 {
    if let some(back) = decode(s) {
        let status: i32 = print_hex(addr(back));
        vec::release(addrm(back));
        return status;
    }
    return 1;
}

fn round_trip(data: ref(Vec[u8])) -> i32 {
    if (deref(data).len > cast(usize, 3221225469)) {
        return 1;
    }
    let s: Str = encode(data);         // "ZmFzdEMgdjEuMA=="
    let status: i32 = decode_hex(addr(s));
    str::dispose(addrm(s));
    return status;
}

fn main() -> i32 {
    let text: Str = str::from_cstr(cstr("fastC v1.0"));
    let status: i32 = round_trip(addr(text.data));
    str::dispose(addrm(text));
    return status;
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/base64>

## `uuid`

Available in the prelude since 1.1. RFC 4122 (now RFC 9562)
version 4 generation, plus parse and format.

```fastc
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

```fastc
use caps::init;

fn main() -> i32 {
    let bundle: Caps = init();
    let u: Uuid = uuid::v4(addr(bundle.rand));
    let s: Str = uuid::format(u);                 // e.g. 3f0c...-....-4...-a...-...
    str::write_line(addr(s));
    if let some(back) = uuid::parse(addr(s)) {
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

```fastc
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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/uuid>

## `crypto-primitives`

Available in the prelude since 1.2 as `mod crypto`:
SHA-256 (FIPS 180-4), HMAC-SHA-256 (RFC 2104), a constant-time
comparison and secure random bytes.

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

```fastc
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

```fastc
use crypto::Sha256;

// Check the remaining byte budget before allocating the chunk.
fn update(ctx: mref(Sha256), chunk: slice(u8)) -> bool {
    let limit: u64 = 2305843009213693951;
    let n = cast(u64, chunk.len);
    if n > limit { return false; }
    if deref(ctx).total > (limit - n) { return false; }
    let data: Vec[u8] = vec::from_slice(chunk);
    crypto::sha256_update(ctx, addr(data));
    vec::release(addrm(data));
    return true;
}

fn main() -> i32 {
    let bundle: Caps = caps::init();
    let msg: Str = str::from_cstr(cstr("abc"));
    let d: Vec[u8] = crypto::sha256(addr(msg.data));
    let h: Str = hex::encode(addr(d));
    str::write_line(addr(h));    // ba7816bf...f20015ad
    str::dispose(addrm(h));

    // A fresh 32-byte key from the OS, and a tag over the message.
    let key: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 32));
    let tag: Vec[u8] = crypto::hmac_sha256(addr(key), addr(msg.data));

    // Verify a tag received from elsewhere without leaking, through
    // timing, how many leading bytes were right.
    let again: Vec[u8] = crypto::hmac_sha256(addr(key), addr(msg.data));
    let valid = crypto::constant_time_compare(addr(tag), addr(again));
    vec::release(addrm(again));
    vec::release(addrm(tag));
    vec::release(addrm(key));
    str::dispose(addrm(msg));

    // The same digest, streamed.
    let ctx: Sha256 = crypto::sha256_new();
    let first = update(addrm(ctx), bytes("a"));
    let second = update(addrm(ctx), bytes("bc"));
    let d2: Vec[u8] = crypto::sha256_finish(addrm(ctx));
    let same = crypto::constant_time_compare(addr(d), addr(d2));
    vec::release(addrm(d2));
    vec::release(addrm(d));
    if !valid { return 1; }
    if (!first) || (!second) { return 3; }
    if !same { return 2; }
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
limit). The library checks its return contracts at run time. The caller
must establish the input bound at V3. Here `update` checks the chunk
length before subtracting it from the limit, then checks the current
total against the remaining budget.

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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/crypto-primitives>

## `regex`

Available in the prelude since 1.2. A Thompson-NFA
engine run as a Pike VM: every NFA state is tracked at once, so there
is no backtracking.

```fastc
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

```fastc
use regex::Regex;
use regex::Match;
use regex::RegexError;

fn main() -> i32 {
    let pat: Str = str::from_cstr(cstr("[a-z]+@[a-z]+\\.[a-z]+"));
    let text: Str = str::from_cstr(cstr("mail bob@example.com or eve@test.org"));
    if let some(re) = regex::compile(addr(pat)) {
        if let some(m) = regex::find(addr(re), addr(text)) {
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
| `\` + any other byte that is not an ASCII letter or digit | That byte literally: `\.`, `\*`, `\\`, `\(`, `\[`, `\{`, ... (in a fastC string literal the backslash itself is written `\\`: `cstr("a\\.b")`; an unknown escape such as `"\."` is a compile error since 1.6) |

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

Implementation: the compiler prelude. Package (facade over the prelude): <https://github.com/fastc-lang/fastc-core/tree/main/packages/regex>

## `csv`

Since 1.5, [fastC#74](https://github.com/fastc-lang/fastC/issues/74).
An RFC 4180 reader and writer. Pure data transform: no capability.

```fastc
use csv::parse_line;     // (line: ref(Str), delim: u8) -> res(Vec[Str], CsvError): one record
use csv::reader;         // (text: ref(Str), delim: u8) -> CsvReader: copies text
use csv::next_record;    // (r: mref(CsvReader)) -> opt(res(Vec[Str], CsvError))
use csv::write_record;   // (out: mref(Str), fields: ref(Vec[Str]), delim: u8) -> void
use csv::release_record; // (rec: mref(Vec[Str])) -> void: every field, then the Vec
use csv::release_reader; // (r: mref(CsvReader)) -> void
use csv::error_message;  // (k: CsvErrorKind) -> raw(u8)
// struct CsvError { kind: CsvErrorKind, line: usize, column: usize }
// enum CsvErrorKind { UnterminatedQuote, JunkAfterQuote, TrailingData }
```

<!-- doc-test: run-stdout -->
```fastc
fn print_csv(out: ref(Str)) {
    let i: usize = 0;
    while (i < str::byte_count(out)) {
        let b: u8 = str::byte_at(out, i);
        if (b != cast(u8, 13)) {
            io::put_char(cast(i32, b));
        }
        i += 1;
    }
}

fn write_row(out: mref(Str), rec: ref(Vec[Str])) -> void {
    if (deref(rec).len == cast(usize, 0)) {
        return;
    }
    // Clone the last field before disposing of the copy (#217).
    let note: Str = vec::get_clone(rec, (deref(rec).len - cast(usize, 1)));
    str::write_line(addr(note));
    str::dispose(addrm(note));
    csv::write_record(out, rec, cast(u8, 59));
}

fn main() -> i32 {
    let text: Str = str::from_cstr(cstr("name,note\r\nada,\"likes \"\"x, y\"\"\"\r\n"));
    let r: CsvReader = csv::reader(addr(text), cast(u8, 44));
    let out: Str = str::make();
    let going: bool = true;
    while (going) {
        if let some(next) = csv::next_record(addrm(r)) {
            if let ok(rec) = next {
                write_row(addrm(out), addr(rec));
                csv::release_record(addrm(rec));
            } else err(e) {
                io::eprintln(csv::error_message(e.kind));
                going = false;
            }
        } else {
            going = false;
        }
    }
    // Print what was written, without the CR of each CRLF.
    print_csv(addr(out));
    str::dispose(addrm(out));
    csv::release_reader(addrm(r));
    str::dispose(addrm(text));
    return 0;
}
```

```text
note
likes "x, y"
name;note
ada;"likes ""x, y"""
```

- **Reading.** A record ends at LF or CRLF outside quotes. A quoted
  field may hold the delimiter, CR, LF and `""` (one `"`). A quote inside
  an unquoted field is data (`a"b` is the field `a"b`), and so is a CR
  that is not followed by LF. Blank lines are skipped. An empty field is
  an empty `Str`; `a,` is two fields.
- **Errors** carry the 1-based line and byte column: an unterminated
  quoted field (at its opening quote) and a byte after a closing quote
  other than the delimiter or a line end (at that byte). `next_record`
  returns the error once and then `none`. `parse_line` accepts one
  record with an optional trailing line end; a second record is
  `TrailingData`.
- **Writing.** `write_record` appends the record and CRLF (RFC 4180).
  It quotes a field only when it holds the delimiter, `"`, CR or LF, or
  when it is the only field and empty (so the line is not blank), and
  doubles `"` inside quotes. Spaces are not quoted: they are part of the
  field. Reading the output back gives the same fields; this round trip
  is tested on generated records.
- **Contracts.** The delimiter must not be `"`, CR or LF, and
  `write_record` needs at least one field (`@requires`).
- Fields are bytes: no character set is assumed, and a NUL byte is
  data. `reader` copies the text, so the original can be freed at once.

Example: `examples/csv_demo.fc`.

Implementation: the compiler prelude. Package (facade over the prelude, fastC 1.5 or later): <https://github.com/fastc-lang/fastc-core/tree/main/packages/csv>

## `sqlite`

A package, not a prelude module: FFI bindings to the system libsqlite3
(3.37 or later) with a safe layer, in
[`packages/sqlite`](https://github.com/fastc-lang/fastc-core/tree/main/packages/sqlite) of fastc-core
(0.2.0, preview, not yet audited). Errors are `res(T, SqlError)`.

```bash
fastc add https://github.com/fastc-lang/fastc-core --path packages/sqlite --name sqlite
fastc run --cflags=-lsqlite3    # fastC 1.3; from 1.4 the package's link_libs links sqlite3
```

The API, with an example (it needs the package, so the documentation
test does not compile it):

```text
mod sqlite;
use sqlite::Db;           // connection
use sqlite::Stmt;         // prepared statement
use sqlite::SqlError;     // SQLite extended result code

// sqlite::open(r: ref(CapFsRead), w: ref(CapFsWrite), path: ref(Str)) -> res(Db, SqlError)
// sqlite::open_memory() -> res(Db, SqlError)
// sqlite::exec(db: ref(Db), sql: raw(u8)) -> res(i64, SqlError)          rows changed
// sqlite::prepare(db: ref(Db), sql: raw(u8)) -> res(Stmt, SqlError)
// sqlite::bind_i64 / bind_f64 / bind_text / bind_blob / bind_null        index from 1
// sqlite::step(s: mref(Stmt)) -> res(bool, SqlError)                     ok(true): a row
// sqlite::column_i64 / column_f64 / column_text / column_blob / column_type / column_is_null
// sqlite::reset, clear_bindings, finalize, close, changes, last_insert_rowid
// sqlite::error_code, primary_code, error_message, last_message

fn count_users(db: ref(Db)) -> i64 {
    let n: i64 = cast(i64, -1);
    if let ok(s) = sqlite::prepare(db, cstr("SELECT count(*) FROM users")) {
        if let ok(row) = sqlite::step(addrm(s)) {
            if (row) {
                n = sqlite::column_i64(addr(s), 0);
            }
        }
        sqlite::finalize(addrm(s));
    }
    return n;
}
```

`open` takes `CapFsRead` and `CapFsWrite`: SQLite reads the database and
writes it and its journal or WAL files, and there is no read-only open
because a read-only connection to a WAL database can still create the
`-wal` and `-shm` files. `open_memory` takes no capability; that holds
because every connection the package opens sets `SQLITE_LIMIT_ATTACHED`
to 0, so SQL cannot reach other files through `ATTACH` or
`VACUUM INTO`.

The misuses SQLite leaves undefined are `@requires` contracts that abort
the program instead: reading a column when `step` has not returned a
row, a column index out of range, using a finalized statement or a
closed database, and a parameter index below 1. The handles are plain
structs, so a copy taken before `finalize` still reads as live.

SQL text is a C string for literals; pass values through `?`
placeholders and `bind_*`.

## Files, standard streams and processes: `fs`, `io`, `proc`

These are prelude modules rather than separate fastc-core packages.
They were added in 1.2
([#66](https://github.com/fastc-lang/fastC/issues/66),
[#67](https://github.com/fastc-lang/fastC/issues/67),
[#73](https://github.com/fastc-lang/fastC/issues/73),
[#68](https://github.com/fastc-lang/fastC/issues/68)); 1.1 has only
`fs::exists`, `fs::size_bytes` and the `io` print and `read_int`
functions.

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

Since 1.3, the calls that return a value also have a `_res`
variant that returns `res(T, FsError)` / `res(T, ProcError)`, so the
error travels with the result (see [Results](results.md)):
`fs::read_bytes_res`, `fs::read_to_str_res`, `fs::stat_res`,
`fs::list_dir_res`, `proc::run_res` and `proc::output_res`. The
`bool`-returning calls keep `last_error()`.

<!-- doc-test: fragment -->
```fastc
let caps: Caps = caps::init();
let path: Str = str::from_cstr(cstr("config.txt"));
if let ok(text) = fs::read_to_str_res(addr(caps.fs_read), addr(path)) {
    // use text, then:
    str::dispose(addrm(text));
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

```fastc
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

```fastc
fn copy_file(rd: ref(CapFsRead), wr: ref(CapFsWrite), src: ref(Str), dst: ref(Str)) -> bool {
    if let some(data) = fs::read_bytes(rd, src) {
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

```fastc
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

```fastc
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

## `vec`, `hashmap` and `str`

The three containers every program uses. All three own heap memory: free
them with `vec::release`, `hashmap::release_map` and `str::dispose` (or
`defer` the call). `fastc doc vec` (and `hashmap`, `str`) lists every
function with its signature.

Each value has one owner (since 1.5, #217): `let w: Vec[i32] = v;`,
passing `v` by value or returning it moves it, and `v` can't be used
again until it is assigned; a release consumes the local it is given.
Lend a container with `addr(v)` / `addrm(v)`, and copy one with
`vec::clone`, `hashmap::clone_map` or `str::clone_str`. Elements are read
by copy, so a container of values that own memory (a `Vec[Str]`, a
`HashMap[i32, Str]`) is read with `vec::get_clone` /
`hashmap::lookup_clone` (a copy you own, made by the element's `Clone`
impl; `Str` has one) or emptied with `vec::pop`, and released with
`vec::release_with(addrm(v), str::dispose)` (also
`hashmap::release_map_with`, `hashset::release_with`,
`deque::release_with`), which releases every element too. `vec::get`,
`hashmap::lookup`, `vec::clone`, `vec::for_each` and the other functions
that copy elements reject such element types. See
[Safety: Ownership](../reference/safety.md#ownership).

- `Vec[T]` is a growable array. `vec::new(seed)` creates an empty one; the
  seed value only fixes `T`. An empty vec allocates nothing until its first
  `push` (since 1.6, [#269](https://github.com/fastc-lang/fastC/issues/269)),
  so an empty seed owns no memory: `vec::new(str::make())` is a
  `Vec[Str]` that leaks nothing. The seed is never stored or released, so
  pass an empty value (`str::make()`, `vec::new(0)`), not one that holds
  data. `vec::get` and `vec::swap` require
  their index to be below `vec::len(v)` (`@requires`): the verifier
  proves it at the call site or the check runs and an out-of-range index
  stops the program (before 1.4 it read or wrote past the buffer,
  [#197](https://github.com/fastc-lang/fastC/issues/197)). `vec::pop`
  returns `opt(T)`, and `vec::map`, `vec::filter`,
  `vec::reduce`, `vec::for_each`, `vec::any`, `vec::all` take a closure or
  a function (see [Closures](closures.md)).
- `HashMap[K, V]` needs keys that implement `Hash` and `Eq`: the integer
  types and `Str`. `hashmap::lookup` returns `opt(V)`; `hashmap::put`
  returns the previous value, if any.
- `Str` is an owned byte string, built from a C string with
  `str::from_cstr(cstr("..."))`. Functions that derive a new string
  (`trim`, `concat_str`, `to_upper`, ...) return a new `Str` the caller
  owns. Since 1.6 `s.len` is its length in bytes (like
  `str::byte_count(addr(s))`).
- *Since 1.6* (RFC 0017): `vec::as_bytes(addrm(v))` (a `Vec[u8]`) and
  `str::as_bytes(addrm(s))` are a `slice(u8)` over the buffer, passed
  straight to a call (see
  [Arrays and slices](arrays-slices.md#slice-views-of-vectors-and-strings)),
  and contracts read a vector's or string's elements with `at(v, i)` (see
  [Contracts](contracts.md#vectors-and-strings-in-contracts)).

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn show(n: i32) -> void {
    print_int(n);
    put_char(10);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 30);
    vec::push(addrm(v), 10);
    vec::push(addrm(v), 20);
    vec::sort(addrm(v));
    show(vec::get(addr(v), cast(usize, 0)));
    show(vec::sum_i32(addr(v)));
    if let some(top) = vec::pop(addrm(v)) {
        show(top);
    }

    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(hashmap::put(addrm(m), 7, 49));
    let k: i32 = 7;
    show(unwrap_or(hashmap::lookup(addr(m), addr(k)), -1));

    let s: Str = str::from_cstr(cstr("  fastc  "));
    let t: Str = str::trim(addr(s));
    show(cast(i32, str::byte_count(addr(t))));

    str::dispose(addrm(s));
    str::dispose(addrm(t));
    hashmap::release_map(addrm(m));
    vec::release(addrm(v));
    return 0;
}
```

```text
10
60
30
49
5
```

### HashMap

Since 1.6, `new_map` and `with_cap_map` derive each map's
SipHash-1-3 key from a process-wide seed and a counter. The runtime reads
OS entropy once on first use. If unavailable, it uses a weaker fallback
based on clocks and addresses. Use `random_map` with `ref(CapRand)` to
require fresh OS entropy and trap if unavailable. `rand::seed` does not
affect map keys.

**Iteration order can differ between runs.** For reproducible iteration
with the same operations and inputs, use fixed keys such as
`hashmap::seeded_map(0, 0, cast(u64, 1), cast(u64, 2))`. Avoid fixed keys
for untrusted input. Resizing and cloning preserve the key.

Integer keys and the full bytes of a `Str` are hashed directly. For a
custom `Hash` implementation the input is its `usize` digest. Distinct
keys with identical digests still collide. Equal keys must hash equally.

- `get` borrows a byte slice for a `Str` key, with no allocation or
  terminator. Like `lookup`, it requires a copyable value.
- `get_mut` calls a function with exclusive access to the value and returns
  false on a miss. The borrow ends before the map can resize.
- `entry` moves both inputs into a vacant slot. For an existing key, its
  callback receives the stored value by mutable reference and owns the
  two unused inputs. Release any owned buffers you don't keep.
- `for_each_ctx` passes a separate mutable context and shared references
  to each live pair. The context cannot alias the map.
- `remove_with` moves both stored objects into the callback on a hit.
  Use it to dispose of owning keys. The older `drop_key` returns only
  the value, and `put` on a hit returns only the previous value.

V3 callers can prove that `count_map` on a shared map returns its `len`.
Both `entry` and `remove_with` report membership **after** the operation
at runtime. The verifier does not infer membership from these calls.

<!-- doc-test: run-stdout -->
```fastc
// The map calls these through a function pointer, so no @requires can
// bound what they get: they saturate instead of overflowing.
fn add_to(old_value: mref(i32), spare: Str, delta: i32) -> void {
    str::dispose(addrm(spare));
    deref(old_value) = math::add_sat_i32(deref(old_value), delta);
}

fn bump(value: mref(i32)) -> void {
    deref(value) = math::add_sat_i32(deref(value), 1);
}

fn sum(total: mref(i32), key: ref(Str), value: ref(i32)) -> void {
    deref(total) = math::add_sat_i32(deref(total), deref(value));
}

fn dispose_pair(key: Str, value: i32) -> void {
    str::dispose(addrm(key));
}

fn main() -> i32 {
    let c: Caps = caps::init();
    let m: HashMap[Str, i32] = hashmap::random_map(addr(c.rand), str::make(), 0);
    discard(hashmap::entry(addrm(m), str::from_bytes(bytes("red")), 2, add_to));
    discard(hashmap::entry(addrm(m), str::from_bytes(bytes("red")), 3, add_to));
    let key: Str = str::from_bytes(bytes("red"));
    discard(hashmap::get_mut(addrm(m), addr(key), bump));
    io::print_int(unwrap_or(hashmap::get(addr(m), bytes("red")), -1));
    io::put_char(10);
    let total: i32 = 0;
    hashmap::for_each_ctx(addr(m), addrm(total), sum);
    io::print_int(total);
    io::put_char(10);
    discard(hashmap::remove_with(addrm(m), addr(key), dispose_pair));
    str::dispose(addrm(key));
    hashmap::release_map(addrm(m));
    return 0;
}
```

```text
6
6
```

### Numbers in strings

Since 1.5, `str` turns integers into text and back
([#70](https://github.com/fastc-lang/fastC/issues/70)). There are no
format strings: each call appends one piece to a `Str` you own, so a line
is built in order.

```fastc
use str::push_str;      // (s: mref(Str), src: ref(Str)) -> void
use str::push_bytes;    // (s: mref(Str), b: slice(u8)) -> void
use str::from_bytes;    // (b: slice(u8)) -> Str
use str::push_i64;      // (s: mref(Str), n: i64) -> void: base 10, "-" when negative
use str::push_u64;      // (s: mref(Str), n: u64) -> void
use str::push_hex_u64;  // (s: mref(Str), n: u64, min_width: usize) -> void: lower case, zero-padded
use str::push_padded;   // (s: mref(Str), src: ref(Str), width: usize, fill: u8, right_align: bool) -> void
use str::from_i64;      // (n: i64) -> Str
use str::parse_i64;     // (s: ref(Str)) -> res(i64, ParseIntError)
use str::parse_u64;     // (s: ref(Str)) -> res(u64, ParseIntError)
use str::parse_error_message;  // (e: ParseIntError) -> raw(u8)
// enum ParseIntError { Empty, InvalidDigit, Overflow }
```

<!-- doc-test: run-stdout -->
```fastc
fn main() -> i32 {
    let line: Str = str::from_cstr(cstr("id="));
    str::push_i64(addrm(line), (cast(i64, -9223372036854775807) - cast(i64, 1)));
    str::push_cstr(addrm(line), cstr(" mask=0x"));
    str::push_hex_u64(addrm(line), cast(u64, 255), cast(usize, 4));
    str::push_byte(addrm(line), cast(u8, 32));
    let n: Str = str::from_i64(cast(i64, 42));
    str::push_padded(addrm(line), addr(n), cast(usize, 6), cast(u8, 48), true);
    str::write_line(addr(line));

    let text: Str = str::from_cstr(cstr("18446744073709551615"));
    if let ok(v) = str::parse_u64(addr(text)) {
        io::print_i64(cast(i64, (v / cast(u64, 1000000000000))));
        io::put_char(10);
    }
    if let err(e) = str::parse_i64(addr(text)) {
        io::println(str::parse_error_message(e));
    }
    str::dispose(addrm(text));
    str::dispose(addrm(n));
    str::dispose(addrm(line));
    return 0;
}
```

```text
id=-9223372036854775808 mask=0x00ff 000042
18446744
number too large or too small to fit in target type
```

- `push_i64` and `push_u64` are exact over the whole range, the `i64`
  minimum included. `push_hex_u64` writes no `0x`; a `min_width` of 0 or
  1 gives the shortest form.
- `push_padded` pads on the left when `right_align` is true (numbers in a
  column), on the right otherwise, and never cuts a longer `src`. Widths
  are bytes, not characters.
- Since 1.6 the destination is exclusively borrowed. To double a string,
  use `str::clone_str` to copy the source, append that copy, then dispose of it.
- `parse_i64` and `parse_u64` take the whole string: an optional sign
  (`+` or `-`; `-` only for `parse_i64`), then one or more ASCII digits.
  Leading zeros are allowed; spaces, `_`, `0x` and trailing text are not.
  The error is `ParseIntError_Empty` for an empty string,
  `ParseIntError_InvalidDigit` for any other byte (or no digits, as in
  `"-"`), and `ParseIntError_Overflow` when every byte is a digit but the
  value is out of range. Both have an `@ensures` that an empty input is an
  error.
- `json::int_value` and the new `json::i64_value` write through
  `push_i64`; `json::find_int` and `toml::find_int` parse through
  `parse_i64`.

### `HashSet` and `Deque`

Since 1.5
([#71](https://github.com/fastc-lang/fastC/issues/71)). The two modules
share function names (`len`, `release`, ...), so import from one and
call the other qualified, as below.

```c
// struct HashSet[T] is a prelude type; T: Hash + Eq (integers and Str).
use hashset::new_set;   // (seed: T) -> HashSet[T]: seed only fixes T
use hashset::insert;    // (s: mref(HashSet[T]), x: T) -> bool: false if already there
use hashset::has;       // (s: ref(HashSet[T]), x: ref(T)) -> bool
use hashset::remove;    // (s: mref(HashSet[T]), x: ref(T)) -> bool: false if absent
use hashset::count;     // (s: ref(HashSet[T])) -> usize; also is_empty
use hashset::for_each;  // (s: ref(HashSet[T]), f: fn(T) -> void)
use hashset::to_vec;    // (s: ref(HashSet[T]), seed: T) -> Vec[T], bucket order
use hashset::release;   // (s: mref(HashSet[T]))

// struct Deque[T] is a prelude type: a ring buffer.
use deque::new;         // (seed: T) -> Deque[T]
use deque::push_back;   // (d: mref(Deque[T]), x: T) -> void; also push_front
use deque::pop_front;   // (d: mref(Deque[T])) -> opt(T); also pop_back
use deque::get;         // (d: ref(Deque[T]), i: usize) -> T, @requires(i < len)
use deque::len;         // (d: ref(Deque[T])) -> usize; also is_empty, front, back, clear
use deque::release;     // (d: mref(Deque[T]))
```

<!-- doc-test: run-stdout -->
```fastc
fn main() -> i32 {
    let seen: HashSet[i32] = hashset::new_set(0);
    let q: Deque[i32] = deque::new(0);
    deque::push_back(addrm(q), 3);
    deque::push_back(addrm(q), 1);
    deque::push_front(addrm(q), 3);
    while (!deque::is_empty(addr(q))) {
        if let some(x) = deque::pop_front(addrm(q)) {
            if (hashset::insert(addrm(seen), x)) {
                io::print_int(x);
                io::put_char(10);
            }
        }
    }
    io::print_int(cast(i32, hashset::count(addr(seen))));
    io::put_char(10);
    deque::release(addrm(q));
    hashset::release(addrm(seen));
    return 0;
}
```

```text
3
1
2
```

- A `HashSet` is a `HashMap[T, bool]` underneath, with the same ownership
  rule: inserting a `Str` stores the struct, so the set shares its buffer.
  `insert` returning false means the set did not take `x`; the caller
  still owns it. Iteration (`for_each`, `to_vec`) is in bucket order, not
  insertion order.
- `Deque` pushes and pops at both ends in amortised O(1) and reads any
  element by index in O(1); `deque::get` requires `i < deque::len(d)`.
  Like `Vec`, its fields are ordinary struct fields: change a deque only
  through `mod deque`.

### Calling them from `@panics(never)` code

A `@panics(never)` function may call a prelude function only if the
prelude function's generated C has no trap at all
([Annotations](annotations.md)). Of the 1.5 additions, these
qualify: `str::push_i64`, `push_u64`, `push_hex_u64`, `push_str`,
`push_padded`, `from_i64`, and in the 2.1 preview `push_bytes`,
`byte_search`, `starts_with`, `ends_with`, `eq`, `find` and `contains_str`;
`deque::new`, `push_back`, `push_front`,
`pop_back`, `pop_front`, `front`, `back`; `vec::truncate`, `reserve`,
`dedup`, `binary_search` and in the 2.1 preview `extend`.
So do `vec::push` and `str::push_byte`, and
the 1.6 `vec::try_push` and `try_reserve`. The ones with an index
`@requires` (`vec::insert_at`, `remove_at`, `copy_range`, `deque::get`),
the parsers (their `@ensures` stays a runtime check) and `hashset` (its
`hashmap` divides by the capacity) can trap, so a `@panics(never)`
caller is rejected with `callee ... may trap`.

Since 1.6 unsigned arithmetic is checked (RFC 0033), and the index and
length arithmetic of those functions would keep overflow checks: the
prelude is never proven in a user's build. Instead they are proven when
fastC is built: each is `@verify(V3)` and `@panics(never)`, fastC's test
suite proves every safety check in them from the prelude's own source
(a generic one at two element types), and their generated C has no
check left. Their arithmetic is proven for whatever their fields hold;
the ring-buffer index of a `Deque` is computed modulo its power-of-two
capacity in wrapping arithmetic, which is exact there.

A `Vec` or `Deque` holds at most `isize::MAX` elements (`SIZE_MAX / 2`,
Rust's limit too). Growing past it (`vec::push`, `vec::reserve` of more
than that in all, a `Deque`'s growth) is an allocation failure, like an
allocation the system refuses: the program stops, and `@panics(never)`
lists it under its `allocation` assumption, not as a trap. The `try_`
functions return `err(AllocError_CapacityOverflow)` instead.

### More `Vec` operations

Since 1.5:

```fastc
use vec::insert_at;      // (v: mref(Vec[T]), i: usize, x: T) -> void, @requires(i <= len)
use vec::remove_at;      // (v: mref(Vec[T]), i: usize) -> T, @requires(i < len)
use vec::truncate;       // (v: mref(Vec[T]), n: usize) -> void: no-op when len <= n
use vec::binary_search;  // (v: ref(Vec[T]), target: ref(T)) -> res(usize, usize), T: Ord
use vec::dedup;          // (v: mref(Vec[T])) -> void: drop repeated neighbours, T: Eq
use vec::copy_range;     // (v: ref(Vec[T]), start: usize, end: usize) -> Vec[T]
use vec::reserve;        // (v: mref(Vec[T]), extra: usize) -> void
```

Since 1.6 (#250):

```fastc
use vec::set;            // (v: mref(Vec[T]), i: usize, x: T) -> void, @requires(i < len)
use vec::replace;        // (v: mref(Vec[T]), i: usize, x: T) -> T, @requires(i < len)
```

`set` overwrites element `i`. For an element type that owns memory (a
`Str`, a `Vec`) it is rejected, since the old element would leak; use
`replace`, which moves `x` in and returns the old element for you to
release (`str::dispose`).

`insert_at` and `remove_at` keep the order (O(n)). `binary_search` on a
vec sorted ascending returns `ok(i)` for a match and `err(i)` for the
index where `insert_at` keeps it sorted. `copy_range` requires
`start <= end` and `end <= vec::len(v)` and returns a new vec. There is
no `Vec`-to-slice view: a slice can only come from C or `bytes("...")`
today, so a view could outlive the vec's buffer. The index preconditions
are checked at run time unless a call site proves them. Since 1.6
the verifier models the length of a `ref(Vec[T])` parameter
(when nothing the function receives could change it), so a call guarded
by `i < vec::len(v)` or a loop `@invariant` passes V3; a local vector's
length is not tracked through `vec::push`, so such calls on it fail V3
(RFC 0014) unless `allow_runtime_checks` is set.

## `math`, `mem`, `env`, `hex` and `base32`

- `math`: `abs_*`, `pow_i32`, `gcd_i32`, and the generic `min`, `max`,
  `clamp` for any `Ord` type.
- `mem`: `alloc`, `resize`, `free_bytes` over `rawm(u8)`, for code that
  manages raw memory (usually next to FFI). They are `unsafe fn`s (since
  1.5, #217), called from `unsafe` blocks. `alloc` may return null; check
  it before use.
- `env::get(addr(caps.env_read), cstr("NAME"))` reads an environment
  variable and needs `CapEnvRead`. It returns a `raw(u8)` C string, null
  when the variable is unset.
- `hex` and `base32` (like `base64`) encode a `Vec[u8]` to a `Str` and
  decode a `Str` to `opt(Vec[u8])`.

<!-- doc-test: run-stdout -->
```fastc
use caps::init;
use io::print_int;
use io::put_char;

fn print_encodings(data: ref(Vec[u8])) -> bool {
    // Hex has the smaller input limit of the two encoders.
    if (deref(data).len > cast(usize, 2147483647)) {
        return false;
    }
    let h: Str = hex::encode(data);
    str::write_line(addr(h));
    let b: Str = base32::encode(data);
    str::write_line(addr(b));
    str::dispose(addrm(h));
    str::dispose(addrm(b));
    return true;
}

fn main() -> i32 {
    print_int(math::clamp(150, 0, 100));
    put_char(10);
    print_int(math::gcd_i32(12, 18));
    put_char(10);

    let data: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(data), cast(u8, 0xCA));
    vec::push(addrm(data), cast(u8, 0xFE));
    let printed: bool = print_encodings(addr(data));
    vec::release(addrm(data));
    if (!printed) {
        return 1;
    }

    let c: Caps = init();
    let home: raw(u8) = env::get(addr(c.env_read), cstr("HOME"));
    discard(home);

    unsafe {
        let p: rawm(u8) = mem::alloc(cast(usize, 16));
        mem::free_bytes(p);
    }

    return 0;
}
```

```text
100
6
cafe
ZL7A====
```

## How to consume

**From the prelude.** The eleven prelude modules need no dependency:

```fastc
use cli::has_flag;
use log::info;
use json::find_int;
```

No `fastc.toml` entries, no lockfile, no `fastc add` step: the compiler
binary is the implementation.

**As packages.** `fastc add` records the package in `fastc.toml` pinned
to a commit of the `fastc-core` repository, with its directory
(`subdir`) and the sha256 of that directory, and `fastc.lock` anchors
it; every build re-verifies the fetched directory against that hash:

```toml
[dependencies]
fastc_core_cli = { git = "https://github.com/fastc-lang/fastc-core", subdir = "packages/cli", rev = "<commit>", sha256 = "..." }
sqlite = { git = "https://github.com/fastc-lang/fastc-core", subdir = "packages/sqlite", rev = "<commit>", sha256 = "..." }
```

`sqlite` is only available this way. For the other eleven the package and
the prelude run the same code, so code written against `use cli::...`
and code written against `mod fastc_core_cli;` behave the same; the
import lines differ.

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
