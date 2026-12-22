#include "solution.h"

int64_t parse_u32(const uint8_t *s, size_t len) {
    if (len == 0) return -1;
    int64_t value = 0;
    for (size_t i = 0; i < len; i++) {
        if (s[i] < '0' || s[i] > '9') return -1;
        value = value * 10 + (s[i] - '0');
        if (value > 4294967295LL) return -1;
    }
    return value;
}
