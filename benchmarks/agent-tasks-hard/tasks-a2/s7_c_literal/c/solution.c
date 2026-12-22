#include "solution.h"

static int dval(uint8_t c, int base) {
    int v;
    if (c >= '0' && c <= '9') v = c - '0';
    else if (c >= 'a' && c <= 'f') v = c - 'a' + 10;
    else if (c >= 'A' && c <= 'F') v = c - 'A' + 10;
    else return -1;
    return v < base ? v : -1;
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
    while (i < n && dval(s[i], base) >= 0) {
        uint64_t d = (uint64_t)dval(s[i], base);
        if (v > (UINT64_MAX - d) / (uint64_t)base) over = 1;
        v = v * (uint64_t)base + d;
        i++;
    }
    if (base == 16 && i == start) return -1;
    int u = 0, l = 0;
    size_t rest = n - i;
    const uint8_t *t = s + i;
    /* suffix: u? (l|ll)? or (l|ll) u? */
    size_t k = 0;
    if (k < rest && (t[k] == 'u' || t[k] == 'U')) { u = 1; k++; }
    if (k + 1 < rest && ((t[k] == 'l' && t[k + 1] == 'l') || (t[k] == 'L' && t[k + 1] == 'L'))) { l = 2; k += 2; }
    else if (k < rest && (t[k] == 'l' || t[k] == 'L')) { l = 1; k++; }
    if (!u && k < rest && (t[k] == 'u' || t[k] == 'U')) { u = 1; k++; }
    if (k != rest || over) return -1;
    int cand[6], m = 0;
    int dec = base == 10;
    if (!u && l == 0) { if (dec) { cand[m++] = 0; cand[m++] = 2; cand[m++] = 4; } else for (int j = 0; j < 6; j++) cand[m++] = j; }
    else if (u && l == 0) { cand[m++] = 1; cand[m++] = 3; cand[m++] = 5; }
    else if (!u && l == 1) { if (dec) { cand[m++] = 2; cand[m++] = 4; } else { cand[m++] = 2; cand[m++] = 3; cand[m++] = 4; cand[m++] = 5; } }
    else if (u && l == 1) { cand[m++] = 3; cand[m++] = 5; }
    else if (!u && l == 2) { cand[m++] = 4; if (!dec) cand[m++] = 5; }
    else cand[m++] = 5;
    static const uint64_t maxv[6] = {0x7FFFFFFF, 0xFFFFFFFF, 0x7FFFFFFFFFFFFFFF, UINT64_MAX, 0x7FFFFFFFFFFFFFFF, UINT64_MAX};
    for (int j = 0; j < m; j++) if (v <= maxv[cand[j]]) { *value = v; return cand[j]; }
    return -1;
}
