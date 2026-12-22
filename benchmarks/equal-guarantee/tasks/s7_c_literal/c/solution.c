#include "solution.h"

/* The value of digit c in `base`, or -1. */
/*@ requires base == 8 || base == 10 || base == 16;
    assigns \nothing;
    ensures -1 <= \result < base;
*/
static int dval(uint8_t c, int base) {
    int v;
    if (c >= '0' && c <= '9') v = c - '0';
    else if (c >= 'a' && c <= 'f') v = c - 'a' + 10;
    else if (c >= 'A' && c <= 'F') v = c - 'A' + 10;
    else return -1;
    return v < base ? v : -1;
}

/* The largest value of type t (0 int, 1 unsigned int, 2 long, 3 unsigned
   long, 4 long long, 5 unsigned long long). */
/*@ requires 0 <= t <= 5;
    assigns \nothing;
*/
static uint64_t max_of(int t) {
    int is_unsigned = t % 2;
    if (t < 2) return is_unsigned ? 0xFFFFFFFFu : 0x7FFFFFFFu;
    return is_unsigned ? UINT64_MAX : (uint64_t)INT64_MAX;
}

int c_int_literal(const uint8_t *s, size_t n, uint64_t *value) {
    size_t i = 0;
    int base = 10;
    if (n >= 2 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X')) { base = 16; i = 2; }
    else if (n >= 1 && s[0] == '0') { base = 8; i = 1; }
    else if (n == 0 || s[0] < '1' || s[0] > '9') return -1;
    size_t start = i;
    uint64_t v = 0;
    int over = 0;
    /*@ loop invariant start <= i <= n;
        loop assigns i, v, over;
        loop variant n - i;
    */
    while (i < n) {
        int dv = dval(s[i], base);
        if (dv < 0) break;
        uint64_t d = (uint64_t)dv;
        if (v > (UINT64_MAX - d) / (uint64_t)base) over = 1;
        v = v * (uint64_t)base + d;
        i++;
    }
    if (base == 16 && i == start) return -1;
    /* suffix: u? (l|ll)? or (l|ll) u? */
    int u = 0, l = 0;
    size_t k = i;
    if (k < n && (s[k] == 'u' || s[k] == 'U')) { u = 1; k++; }
    if (k + 1 < n && ((s[k] == 'l' && s[k + 1] == 'l') || (s[k] == 'L' && s[k + 1] == 'L'))) { l = 2; k += 2; }
    else if (k < n && (s[k] == 'l' || s[k] == 'L')) { l = 1; k++; }
    if (!u && k < n && (s[k] == 'u' || s[k] == 'U')) { u = 1; k++; }
    if (k != n || over) return -1;
    int dec = base == 10;
    /* The candidate types, in the standard's order, are the allowed ones in increasing number. */
    /*@ loop invariant 0 <= t <= 6;
        loop assigns t;
        loop variant 6 - t;
    */
    for (int t = 0; t < 6; t++) {
        int is_unsigned = t % 2, size = t / 2;
        if (u && !is_unsigned) continue;
        if (!u && dec && is_unsigned) continue;
        if (size < l) continue;
        if (v <= max_of(t)) {
            *value = v;
            return t;
        }
    }
    return -1;
}
