//! Pancake routines for what Pancake has no primitive for, and the C
//! side of the FFI boundary.
//!
//! Pancake has no division or remainder (`Div` / `Mod` are commented out
//! of `panLang`) and no 16-bit loads outside shared memory. The routines
//! below fill those gaps in Pancake itself, so they are compiled by the
//! verified compiler like the rest of the program. They are tested here
//! (differentially, against the C backend), and are to be proven in HOL4
//! in M2 (#234); [`UDIVMOD`] and [`SDIVMOD`] are proven.
//!
//! Every value is a 64-bit word. A fastC integer is held in its
//! *canonical* form: sign-extended for a signed type, zero-extended for
//! an unsigned one; a `bool` is 0 or 1.

/// Unsigned 64-bit division and remainder: `<n / d, n % d>`. `d` must be
/// nonzero (callers trap first). Restoring division, one quotient bit per
/// iteration, 64 iterations.
///
/// **Proven** (#234, M2): this text is `formal-hol4/pancake/fc_udivmod.pnk`
/// (a test checks they are the same), which HOL4 proves the `pancake`
/// compiler's own parser reads as the function of `fc_udivmodTheory`
/// (`udivmod_parses`), and whose body returns `<n // d, word_mod n d>` for
/// every 64-bit `n` and nonzero `d`, in Pancake's semantics, using 64 ticks
/// of the clock (`udivmod_body_correct`).
pub const UDIVMOD: &str = "\
fun {1,1} fc_udivmod(1 n, 1 d) {
  var 1 q = 0;
  var 1 r = 0;
  var 1 i = 64;
  while (i != 0) {
    i = i - 1;
    var 1 top = r >>> 63;
    r = (r << 1) | ((n >>> i) & 1);
    q = q << 1;
    if (top | (r >=+ d)) {
      r = r - d;
      q = q | 1;
    }
  }
  return <q, r>;
}
";

/// Signed 64-bit division and remainder, truncating as C does: the
/// quotient's sign is the product of the operands' signs, the
/// remainder's is the dividend's. `b` is nonzero and `<MIN, -1>` is
/// excluded at the operation's own width (callers trap first), so the
/// results fit.
///
/// **Proven** (#234, M2): this text is `formal-hol4/pancake/fc_sdivmod.pnk`
/// (a test checks they are the same), which the `pancake` compiler's
/// parser reads as the function of `fc_sdivmodTheory` (`sdivmod_parses`).
/// With `fc_udivmod` in the code table and `b` nonzero, its body returns
/// `<word_quot a b, word_rem a b>` (HOL4's signed truncating division and
/// remainder) using 65 ticks of the clock (`sdivmod_body_correct`).
pub const SDIVMOD: &str = "\
fun {1,1} fc_sdivmod(1 a, 1 b) {
  var 1 ua = a;
  var 1 ub = b;
  if (a < 0) {
    ua = (0 - a);
  }
  if (b < 0) {
    ub = (0 - b);
  }
  var {1,1} qr = fc_udivmod(ua, ub);
  var 1 q = qr.0;
  var 1 r = qr.1;
  if (((a < 0) ^ (b < 0)) == 1) {
    q = (0 - q);
  }
  if (a < 0) {
    r = (0 - r);
  }
  return <q, r>;
}
";

/// Signed 64-bit multiplication that traps on overflow (Pancake's `*`
/// keeps the low 64 bits, and there is no high half). The magnitudes are
/// multiplied in 32-bit limbs; any carry out of 64 bits, or a magnitude
/// past `2^63 - 1` (`2^63` for a negative product), traps.
pub const SMUL64: &str = "\
fun 1 fc_smul64(1 a, 1 b) {
  var 1 ua = a;
  var 1 ub = b;
  if (a < 0) {
    ua = (0 - a);
  }
  if (b < 0) {
    ub = (0 - b);
  }
  var 1 a1 = (ua >>> 32);
  var 1 a0 = (ua & 4294967295);
  var 1 b1 = (ub >>> 32);
  var 1 b0 = (ub & 4294967295);
  if (((a1 != 0) & (b1 != 0)) == 1) {
    @fc_trap(0, 0, 0, 0);
    return 0;
  }
  var 1 cross = ((a1 * b0) + (a0 * b1));
  if (cross >=+ 4294967296) {
    @fc_trap(0, 0, 0, 0);
    return 0;
  }
  var 1 lo = (a0 * b0);
  var 1 m = (lo + (cross << 32));
  if (m <+ lo) {
    @fc_trap(0, 0, 0, 0);
    return 0;
  }
  if (((a < 0) ^ (b < 0)) == 0) {
    if (m >+ 9223372036854775807) {
      @fc_trap(0, 0, 0, 0);
      return 0;
    }
    return m;
  }
  if (m >+ 9223372036854775808) {
    @fc_trap(0, 0, 0, 0);
    return 0;
  }
  return (0 - m);
}
";

/// A 16-bit little-endian load from internal memory, from two byte
/// loads (Pancake has `ld8` and `ld32` but no 16-bit load outside shared
/// memory). Not used by the integer core; for the memory stage (M4).
pub const LOAD16: &str = "\
fun 1 fc_load16(1 addr) {
  var 1 lo = ld8 addr;
  var 1 hi = ld8 (addr + 1);
  return (lo | (hi << 8));
}
";

/// A 16-bit little-endian store to internal memory, as two byte stores.
/// For the memory stage (M4).
pub const STORE16: &str = "\
fun 1 fc_store16(1 addr, 1 v) {
  st8 addr, (v & 255);
  st8 (addr + 1), ((v >>> 8) & 255);
  return 0;
}
";

/// The C side of the FFI boundary, with `contracts` as the messages of
/// the program's contract checks (indexed by the word `@fc_contract`
/// passes). Trusted, like `fastc_runtime.h`, whose functions it calls so
/// that I/O, traps and contract failures behave exactly as in the C
/// backend.
pub fn ffi_c(contracts: &[String]) -> String {
    let mut table = String::new();
    for m in contracts {
        table.push_str("    \"");
        for ch in m.chars() {
            match ch {
                '\\' => table.push_str("\\\\"),
                '"' => table.push_str("\\\""),
                c if c.is_ascii() && !c.is_ascii_control() => table.push(c),
                _ => table.push('?'),
            }
        }
        table.push_str("\",\n");
    }
    if contracts.is_empty() {
        table.push_str("    \"\",\n");
    }
    FFI_C
        .replace("@COUNT@", &contracts.len().to_string())
        .replace("@TABLE@", table.trim_end_matches('\n'))
}

const FFI_C: &str = r#"/* Generated by fastc: the C side of the FFI boundary of a program built
 * with the Pancake backend (docs/backends.md). Everything here is
 * trusted: the entry point, memory set-up, and one stub per FFI call. Each
 * stub calls the same fastc_runtime.h function the C backend calls, so
 * output, traps and contract failures behave the same.
 *
 * Every FFI call passes its data through its second byte array: one
 * 64-bit word (8 bytes, little-endian), or none. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "fastc_runtime.h"

extern void cml_main(void);
extern void *cml_heap;
extern void *cml_stack;
extern void *cml_stackend;

static const char *const fc_pnk_contracts[] = {
@TABLE@
};
static const long fc_pnk_contract_count = @COUNT@;

static int64_t fc_pnk_word(const unsigned char *a, long alen) {
    int64_t v = 0;
    if (alen == 8) memcpy(&v, a, 8);
    return v;
}

static void fc_pnk_set_word(unsigned char *a, long alen, int64_t v) {
    if (alen == 8) memcpy(a, &v, 8);
}

/* The generated code exits through here: 0 when `main` returns without
 * the exit FFI call (it never does), 1 or 2 when the heap or stack is
 * exhausted. */
void cml_exit(int code) {
    if (code == 0) exit(0);
    fprintf(stderr, "fastc: the Pancake runtime ran out of %s; aborting\n",
            code == 2 ? "stack" : "memory");
    fc_abort();
}

void cml_err(int code) { cml_exit(code); }

void *cml_install(unsigned char *src, size_t len, unsigned char *dest) {
    memmove(dest, src, len);
    return dest;
}

void ffifc_trap(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen; (void)a; (void)alen;
    fc_trap();
}

void ffifc_contract(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    int64_t k = fc_pnk_word(a, alen);
    fc_contract_fail(k >= 0 && k < fc_pnk_contract_count ? fc_pnk_contracts[k]
                                                          : "(unknown clause)");
}

void ffifc_exit(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    exit((int)(int32_t)fc_pnk_word(a, alen));
}

void ffifc_print_i32(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    (void)fc_print_i32((int32_t)fc_pnk_word(a, alen));
}

void ffifc_print_i64(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    (void)fc_print_i64(fc_pnk_word(a, alen));
}

void ffifc_putchar(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    (void)fc_putchar((int32_t)fc_pnk_word(a, alen));
}

void ffifc_read_i32(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    fc_pnk_set_word(a, alen, (int64_t)fc_read_i32());
}

void ffifc_read_i64(unsigned char *c, long clen, unsigned char *a, long alen) {
    (void)c; (void)clen;
    fc_pnk_set_word(a, alen, fc_read_i64());
}

/* The Pancake heap holds one scratch word for FFI data; the stack is for
 * calls. Override the stack size, in MiB, with FASTC_PANCAKE_STACK_MB. */
int main(int argc, char **argv) {
    fc_args_init(argc, argv);
    size_t mib = 1024 * 1024;
    size_t heap = 1 * mib;
    size_t stack = 256 * mib;
    const char *env = getenv("FASTC_PANCAKE_STACK_MB");
    if (env != NULL && atol(env) > 0) stack = (size_t)atol(env) * mib;
    cml_heap = malloc(heap + stack);
    if (cml_heap == NULL) {
        fputs("fastc: cannot allocate the Pancake heap and stack\n", stderr);
        return 3;
    }
    cml_stack = (unsigned char *)cml_heap + heap;
    cml_stackend = (unsigned char *)cml_stack + stack;
    cml_main();
    return 0;
}
"#;

#[cfg(test)]
mod tests {
    /// The unsigned division routine is the text HOL4 proves correct.
    #[test]
    fn udivmod_is_the_proven_text() {
        let proven = include_str!("../../../../formal-hol4/pancake/fc_udivmod.pnk");
        assert_eq!(super::UDIVMOD, proven);
    }

    /// The signed division routine is the text HOL4 proves correct.
    #[test]
    fn sdivmod_is_the_proven_text() {
        let proven = include_str!("../../../../formal-hol4/pancake/fc_sdivmod.pnk");
        assert_eq!(super::SDIVMOD, proven);
    }
}
