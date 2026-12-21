#include "solution.h"

int64_t rle_encode(const uint8_t *src, size_t n, uint8_t *dst, size_t cap) {
    size_t w = 0, i = 0;
    while (i < n) {
        uint8_t b = src[i];
        size_t run = 1;
        while (i + run < n && run < 255 && src[i + run] == b) run++;
        if (cap - w < 2) return -1;
        dst[w++] = (uint8_t)run;
        dst[w++] = b;
        i += run;
    }
    return (int64_t)w;
}
