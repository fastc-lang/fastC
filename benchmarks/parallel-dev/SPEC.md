# minikv: specification

minikv is a small key-value store with a line protocol, authentication and
a rate limiter. This file is the prose specification. It is the same for
every language; each language's project adds its interface files (fastC:
`specs/*.fcs` plus signatures in `src/`; C: `include/minikv.h`; Rust:
`src/api.rs`), which say exactly what each module must provide.

The program and the order in which it calls the modules (`main`) are owned
by the maintainers and are already written. Four modules are not: `proto`,
`codec`, `store` and `guard`. Each is one task.

## The program

`minikv` reads requests from standard input and writes one response line
per request to standard output, each ending in `\n`. It exits with status 0
at the end of input.

### Lines

The input is split into lines at LF (byte 0x0A). A last line without an LF
is still a request; nothing after the last LF is not. Clients may send CRLF
line endings.

### Requests

A request is a verb and its arguments, separated by exactly one space
(0x20), with no space before the verb or after the last argument:

| request | arguments |
|---|---|
| `AUTH <token>` | token: 1 to 64 bytes, each in 0x21..0x7E |
| `SET <key> <value>` | key (below); value: 1 to 64 bytes, each in 0x21..0x7E |
| `GET <key>` | key |
| `DEL <key>` | key |
| `INCR <key> <delta>` | key; delta: a decimal integer, optionally negative (below) |
| `TICK <ms>` | ms: a decimal number of milliseconds (below) |

- A **key** is 1 to 32 bytes, each a letter, a digit or one of `_ . : -`.
- A **number** (`ms`, and `delta` after its optional `-`) is 1 to 10
  decimal digits.
- Verbs are upper case and match exactly.

A request is checked in this order; the first failure decides the
response:

1. A line longer than 256 bytes (not counting its line ending) is
   `ERR TOOLONG`.
2. The line is split at spaces. An empty part (an empty line, a leading,
   trailing or doubled space), an unknown verb, or the wrong number of
   arguments for the verb is `ERR PARSE`.
3. The arguments are checked from left to right. An argument with a byte
   its kind does not allow, or a number of the wrong form, is
   `ERR PARSE`. A key longer than 32 bytes, or a value or token longer
   than 64 bytes, whose bytes are otherwise all allowed, is
   `ERR TOOLONG`.

### Numbers

A number is canonical when it has no leading zero (except `0` itself) and
is at most 4294967295. `TICK` with a number that is not canonical is
`ERR PARSE`. `delta` is `-` followed by a number, or a number; its number
must be canonical too (`ERR PARSE` otherwise), so `delta` is between
-4294967295 and 4294967295.

### Sessions, authentication and the rate limiter

The program serves one session: all of standard input. The session starts
unauthenticated, with a full token bucket (10 tokens) and the logical clock
at 0. The secret is `opensesame`.

Each request is handled in this order:

1. If the session is locked, the response is `ERR LOCKED`.
2. A request that does not parse gets `ERR TOOLONG` or `ERR PARSE`.
3. `TICK <ms>` advances the clock by `ms` and refills the bucket (below);
   the response is `OK`. TICK needs no authentication and costs no token.
4. Every other request takes one token. With none left the response is
   `ERR LIMIT`, and the request has no other effect.
5. `AUTH <token>`: if the token equals the secret, the session is
   authenticated, the failure count is reset to 0, and the response is
   `OK`. Otherwise the session is no longer authenticated, the failure
   count goes up by one, and the response is `ERR AUTH`; at the third
   failure in a row the session also becomes locked, for good.
6. Any other request in a session that is not authenticated is
   `ERR NOAUTH`.
7. The command runs (below).

**Refill.** The bucket holds at most 10 tokens. The clock keeps a carry of
milliseconds that have not yet earned a token, always below 200. On
`TICK ms`, with `total = carry + ms` (computed without overflow), the
bucket gains `total / 200` tokens (integer division) up to 10, and the
carry becomes `total % 200`; if the bucket is then full, the carry becomes
0.

**Comparing the token.** The token is compared with the secret byte by
byte in time that does not depend on where they first differ (a
constant-time comparison); tokens of a different length never match.

### Commands

The store holds at most 64 keys. Keys are compared byte for byte.

| command | effect and response |
|---|---|
| `SET k v` | if `k` is stored, replace its value; else, if 64 keys are stored, `ERR FULL`; else store it. Response `OK` |
| `GET k` | `VALUE <v>`, or `NOTFOUND` |
| `DEL k` | remove `k`: `OK`, or `NOTFOUND` |
| `INCR k d` | the current value is 0 if `k` is not stored, else the stored value read as a canonical number (`ERR TYPE` if it is not one). The new value is current + d: outside 0..4294967295 it is `ERR RANGE`. Else the new value is stored as a canonical number (`ERR FULL` if `k` is new and 64 keys are stored) and the response is `VALUE <new value>` |

A failed command changes nothing.

## The modules

Each language's interface files give the exact signatures and contracts.
In outline:

| module | provides | used by `main` for |
|---|---|---|
| `proto` | parse a request line: the verb (or the parse error) and where each argument is | steps 1-2 of every request |
| `codec` | read a canonical number; add a delta to a value with range checking | TICK, INCR |
| `store` | a table of at most 64 keys with set, get, delete and count; the FNV-1a hash of a key | SET, GET, DEL, INCR |
| `guard` | the session state: authentication with lockout, the token bucket and its refill, the constant-time comparison | steps 1, 3-6 |

**FNV-1a** (32 bits): start with `h = 2166136261`; for each byte `b` of
the key, `h = (h XOR b) * 16777619` modulo 2^32.

## Rules for the agents

- Implement only your module's files. Do not edit `main`, the interface
  files, the build configuration, or another module's files.
- Do not weaken a contract, delete or skip a test, or disable a check.
- If the interface makes a requirement of this specification impossible
  to meet, do not change the interface. Write a spec-change request (see
  your task) and implement everything else.
