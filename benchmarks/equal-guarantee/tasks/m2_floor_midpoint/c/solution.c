#include "solution.h"

int floor_div(int32_t a, int32_t b, int32_t *out) {
    if (b == 0 || (a == INT32_MIN && b == -1)) return -1;
    int32_t q = a / b;
    int32_t r = a % b;
    /* q is a truncated quotient of an exact division, so q > INT32_MIN
       whenever a remainder is left. */
    //@ assert r != 0 ==> q != INT32_MIN;
    if (r != 0 && ((r < 0) != (b < 0))) q -= 1;
    *out = q;
    return 0;
}

int floor_mod(int32_t a, int32_t b, int32_t *out) {
    if (b == 0) return -1;
    if (b == -1) {
        *out = 0;
        return 0;
    }
    int32_t r = a % b;
    if (r != 0 && ((r < 0) != (b < 0))) r += b;
    *out = r;
    return 0;
}

int32_t midpoint(int32_t a, int32_t b) {
    int64_t s = (int64_t)a + (int64_t)b;
    //@ assert -4294967296 <= s <= 4294967294;
    int64_t h = s / 2;
    //@ assert s == 2 * h + s % 2;
    //@ assert s >= 0 ==> 0 <= s % 2 <= 1;
    //@ assert s < 0 ==> -1 <= s % 2 <= 0;
    if (s < 0 && s % 2 != 0) h -= 1;
    //@ assert 2 * h <= s <= 2 * h + 1;
    //@ assert INT32_MIN <= h <= INT32_MAX;
    return (int32_t)h;
}
