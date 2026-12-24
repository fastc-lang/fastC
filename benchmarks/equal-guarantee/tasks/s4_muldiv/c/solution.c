#include "solution.h"

/* |x| as an unsigned 64-bit value (exact, also for INT64_MIN). */
/*@ assigns \nothing;
    ensures x != 0 ==> \result != 0;
    ensures \result <= 9223372036854775808;
*/
static uint64_t mag(int64_t x) {
    return x < 0 ? (uint64_t)0 - (uint64_t)x : (uint64_t)x;
}

int scale(int64_t a, int64_t num, int64_t den, int mode, int64_t *out) {
    if (den == 0 || mode < 0 || mode > 4) return -1;
    int neg = (a < 0) != (num < 0);
    if (den < 0) neg = !neg;
    uint64_t ua = mag(a), un = mag(num), ud = mag(den);
    if (ua == 0 || un == 0) neg = 0;

    /* The 128-bit product ua * un as hi:lo, from 32-bit halves. */
    uint64_t a0 = ua & 0xFFFFFFFFu, a1 = ua >> 32;
    uint64_t b0 = un & 0xFFFFFFFFu, b1 = un >> 32;
    uint64_t p00 = a0 * b0, p01 = a0 * b1, p10 = a1 * b0, p11 = a1 * b1;
    uint64_t mid = (p00 >> 32) + (p01 & 0xFFFFFFFFu) + (p10 & 0xFFFFFFFFu);
    uint64_t lo = (mid << 32) | (p00 & 0xFFFFFFFFu);
    uint64_t hi = p11 + (p01 >> 32) + (p10 >> 32) + (mid >> 32);

    /* Long division of hi:lo by ud (1 <= ud <= 2^63): quotient qh:ql, remainder r. */
    uint64_t qh = 0, ql = 0, r = 0;
    int bit = 127;
    /*@ loop invariant -1 <= bit <= 127;
        loop invariant 1 <= ud <= 9223372036854775808;
        loop invariant r < ud;
        loop assigns bit, r, qh, ql;
        loop variant bit + 1;
    */
    while (bit >= 0) {
        uint64_t b = bit >= 64 ? (hi >> (bit - 64)) % 2u : (lo >> bit) % 2u;
        r = r * 2u + b; /* r < ud <= 2^63, so no wrap */
        if (r >= ud) {
            r -= ud;
            if (bit >= 64) qh |= (uint64_t)1 << (bit - 64);
            else ql |= (uint64_t)1 << bit;
        }
        bit--;
    }

    /* Round the magnitude: up (away from zero) or not. */
    int up = 0;
    if (r != 0) {
        uint64_t twice = r * 2u; /* r < ud <= 2^63, so no wrap */
        switch (mode) {
        case 0: up = neg; break;
        case 1: up = !neg; break;
        case 2: up = 0; break;
        case 3: up = twice > ud || (twice == ud && (ql & 1u)); break;
        default: up = twice >= ud; break;
        }
    }
    if (up) {
        ql += 1;
        if (ql == 0) qh += 1;
    }
    if (qh != 0) return -1;
    if (!neg) {
        if (ql > (uint64_t)INT64_MAX) return -1;
        *out = (int64_t)ql;
    } else {
        if (ql > (uint64_t)INT64_MAX + 1u) return -1;
        *out = ql == (uint64_t)INT64_MAX + 1u ? INT64_MIN : -(int64_t)ql;
    }
    return 0;
}
