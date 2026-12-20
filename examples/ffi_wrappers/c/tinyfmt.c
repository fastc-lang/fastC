/* A stand-in for a third-party C library, used by format_int.fc.
 *
 * tf_format_i32 has snprintf's contract: it writes at most `cap` bytes
 * to `buf`, including the terminating NUL, and returns the length the
 * whole text needs (not counting the NUL), or a negative value on an
 * encoding error. The caller must pass a buffer of at least `cap`
 * bytes; nothing in C checks that.
 *
 * The parameter types match the prototype fastC emits for
 *     unsafe fn tf_format_i32(buf: rawm(u8), cap: usize, v: i32) -> i32;
 */
#include <inttypes.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

int32_t tf_format_i32(uint8_t *buf, size_t cap, int32_t v) {
    return (int32_t)snprintf((char *)buf, cap, "%" PRId32, v);
}
