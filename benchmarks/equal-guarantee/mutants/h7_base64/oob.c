/* Mutant: an off-by-one write past out on the last group. */
#include "solution.h"

/* The value of base64 digit c, or -1. */
/*@ assigns \nothing;
    ensures -1 <= \result <= 63;
*/
static int val(uint8_t c) {
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return c - 'a' + 26;
    if (c >= '0' && c <= '9') return c - '0' + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
}

int64_t b64_decode(const uint8_t *in, size_t n, uint8_t *out) {
    if (n % 4 != 0) return -1;
    size_t w = 0;
    size_t i = 0;
    /*@ loop invariant 0 <= i <= n;
        loop invariant i % 4 == 0;
        loop invariant w == i / 4 * 3;
        loop assigns i, w, out[0 .. n / 4 * 3 - 1];
        loop variant n - i;
    */
    while (i < n) {
        int last = i + 4 == n;
        int pad = 0;
        if (last && in[i + 3] == '=') pad = in[i + 2] == '=' ? 2 : 1;
        int v0 = val(in[i]);
        int v1 = val(in[i + 1]);
        int v2 = pad < 2 ? val(in[i + 2]) : 0;
        int v3 = pad < 1 ? val(in[i + 3]) : 0;
        if (v0 < 0 || v1 < 0 || v2 < 0 || v3 < 0) return -1;
        if (pad == 2 && (v1 & 0x0F)) return -1;
        if (pad == 1 && (v2 & 0x03)) return -1;
        uint32_t x = ((uint32_t)v0 << 18) | ((uint32_t)v1 << 12) | ((uint32_t)v2 << 6) | (uint32_t)v3;
        out[w] = (uint8_t)(x >> 16);
        out[w + 1] = (uint8_t)(x >> 8);
        out[w + 2] = (uint8_t)x;
        if (pad == 0 && i + 4 == n) out[w + 3] = 0;
        w += 3 - (size_t)pad;
        i += 4;
        if (pad != 0) break;
    }
    return (int64_t)w;
}
