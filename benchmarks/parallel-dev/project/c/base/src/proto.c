/* proto: the request parser (SPEC.md, "Requests"). The interface is in
 * include/minikv.h. */
#include "minikv.h"

bool proto_key_byte(uint8_t b) {
    (void)b; /* TODO(proto) */
    return false;
}

bool proto_value_byte(uint8_t b) {
    (void)b; /* TODO(proto) */
    return false;
}

int proto_parse_command(const uint8_t *line, size_t len) {
    (void)line; (void)len; /* TODO(proto) */
    return E_PARSE;
}

size_t proto_arg(const uint8_t *line, size_t len, int idx, size_t *start) {
    (void)line; (void)len; (void)idx; /* TODO(proto) */
    *start = 0;
    return 0;
}
