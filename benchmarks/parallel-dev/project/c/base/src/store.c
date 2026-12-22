/* store: a table of at most 64 keys (SPEC.md, "Commands"). The interface
 * is in include/minikv.h. */
#include <stdlib.h>
#include "minikv.h"

struct kv_store {
    int todo; /* TODO(store): the table's fields */
};

uint32_t store_fnv_step(uint32_t h, uint8_t b) {
    (void)b; /* TODO(store) */
    return h;
}

uint32_t store_key_hash(const uint8_t *key, size_t len) {
    (void)key; (void)len; /* TODO(store) */
    return 0;
}

kv_store *store_new(void) {
    return calloc(1, sizeof(kv_store)); /* TODO(store) */
}

void store_free(kv_store *s) {
    free(s); /* TODO(store) */
}

uint32_t store_count(const kv_store *s) {
    (void)s; /* TODO(store) */
    return 0;
}

bool store_set(kv_store *s, const uint8_t *key, size_t klen, const uint8_t *value, size_t vlen) {
    (void)s; (void)key; (void)klen; (void)value; (void)vlen; /* TODO(store) */
    return false;
}

bool store_get(const kv_store *s, const uint8_t *key, size_t klen, uint8_t *out, size_t *vlen) {
    (void)s; (void)key; (void)klen; (void)out; (void)vlen; /* TODO(store) */
    return false;
}

bool store_del(kv_store *s, const uint8_t *key, size_t klen) {
    (void)s; (void)key; (void)klen; /* TODO(store) */
    return false;
}
