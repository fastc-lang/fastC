/* codec: numbers (SPEC.md, "Numbers" and INCR). The interface is in
 * include/minikv.h. */
#include "minikv.h"

int64_t codec_digit_step(int64_t acc, uint8_t digit) {
    (void)acc; (void)digit; /* TODO(codec) */
    return -1;
}

int64_t codec_apply_delta(uint32_t value, uint32_t delta) {
    (void)value; (void)delta; /* TODO(codec) */
    return -1;
}

int64_t codec_parse_u32(const uint8_t *s, size_t len) {
    (void)s; (void)len; /* TODO(codec) */
    return -1;
}
