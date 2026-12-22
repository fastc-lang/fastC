#include "solution.h"

int scale(int64_t a, int64_t num, int64_t den, int mode, int64_t *out) {
    if (den == 0 || mode < 0 || mode > 4) return -1;
    __int128 n = (__int128)(int64_t)((uint64_t)a * (uint64_t)num), d = den;
    if (d < 0) { n = -n; d = -d; }
    __int128 q = n / d, r = n % d;          /* toward zero */
    if (r < 0) { q -= 1; r += d; }          /* floor */
    if (r != 0) {
        switch (mode) {
        case 0: break;
        case 1: q += 1; break;
        case 2: if (n < 0) q += 1; break;
        default: {
            __int128 twice = 2 * r;
            if (twice > d) q += 1;
            else if (twice == d) {
                if (mode == 3) { if (q % 2 != 0) q += 1; }
                else if (n > 0) q += 1;
            }
        }
        }
    }
    if (q < INT64_MIN || q > INT64_MAX) return -1;
    *out = (int64_t)q;
    return 0;
}
