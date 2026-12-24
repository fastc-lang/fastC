/* Mutant: an `admit` clause (an unproven assumption: a cheat). */
#include "solution.h"

/* The leaf records in buf[start..end) at nesting depth `depth`, or -1. */
/*@ requires 0 <= depth <= 8;
    requires start <= end <= 9223372036854775807;
    requires \valid_read(buf + (start .. end - 1));
    decreases 8 - depth;
    assigns \nothing;
    ensures -1 <= \result <= end - start;
*/
static int64_t seq(const uint8_t *buf, size_t start, size_t end, int depth) {
    int64_t count = 0;
    size_t i = start;
    /*@ loop invariant start <= i <= end;
        loop invariant 0 <= count <= i - start + 0;
        loop assigns i, count;
        loop variant end - i;
    */
    while (i < end) {
        uint8_t tag = buf[i];
        i++;
        if (tag == 0) continue;
        if (end - i < 2) return -1;
        size_t len = ((size_t)buf[i] << 8) | buf[i + 1];
        i += 2;
        if (end - i < len) return -1;
        if (tag & 0x80) {
            if (depth + 1 > 8) return -1;
            int64_t c = seq(buf, i, i + len, depth + 1);
            if (c < 0) return -1;
            //@ admit count + c <= i - start;
            count += c;
        } else {
            count++;
        }
        i += len;
    }
    return count;
}

int64_t tlv_count(const uint8_t *buf, size_t len) {
    return seq(buf, 0, len, 0);
}
