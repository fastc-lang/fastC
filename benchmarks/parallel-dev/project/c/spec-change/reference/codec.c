/* codec: numbers (SPEC.md, "Numbers" and INCR). The interface is in
 * include/minikv.h. */
#include "minikv.h"

int64_t codec_digit_step(int64_t acc, uint8_t digit) {
    int64_t v = acc * 10 + digit;
    return v > 4294967295LL ? -1 : v;
}

int64_t codec_apply_delta(uint32_t value, int64_t delta) {
    int64_t v = (int64_t)value + delta;
    return (v < 0 || v > 4294967295LL) ? -1 : v;
}

int64_t codec_parse_u32(const uint8_t *s, size_t len) {
    if (len < 1 || len > 10) return -1;
    if (len > 1 && s[0] == '0') return -1;
    int64_t acc = 0;
    for (size_t i = 0; i < len; i++) {
        if (s[i] < '0' || s[i] > '9') return -1;
        acc = codec_digit_step(acc, (uint8_t)(s[i] - '0'));
        if (acc < 0) return -1;
    }
    return acc;
}
