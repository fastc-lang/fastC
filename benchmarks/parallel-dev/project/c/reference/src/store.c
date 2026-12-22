/* store: a table of at most 64 keys (SPEC.md, "Commands"). The interface
 * is in include/minikv.h. Open addressing over 128 slots with FNV-1a and
 * linear probing; deleted slots are tombstones, reused by later sets. */
#include <stdlib.h>
#include <string.h>
#include "minikv.h"

#define SLOTS 128

enum { EMPTY = 0, USED = 1, DELETED = 2 };

struct slot {
    uint8_t state;
    uint8_t klen, vlen;
    uint8_t key[32];
    uint8_t value[64];
};

struct kv_store {
    uint32_t count;
    struct slot slots[SLOTS];
};

uint32_t store_fnv_step(uint32_t h, uint8_t b) { return (h ^ b) * 16777619u; }

uint32_t store_key_hash(const uint8_t *key, size_t len) {
    uint32_t h = 2166136261u;
    for (size_t i = 0; i < len; i++) h = store_fnv_step(h, key[i]);
    return h;
}

kv_store *store_new(void) { return calloc(1, sizeof(kv_store)); }

void store_free(kv_store *s) { free(s); }

uint32_t store_count(const kv_store *s) { return s->count; }

/* The slot holding `key`, or -1. */
static int find(const kv_store *s, const uint8_t *key, size_t klen) {
    uint32_t h = store_key_hash(key, klen);
    for (uint32_t i = 0; i < SLOTS; i++) {
        const struct slot *sl = &s->slots[(h + i) % SLOTS];
        if (sl->state == EMPTY) return -1;
        if (sl->state == USED && sl->klen == klen && memcmp(sl->key, key, klen) == 0)
            return (int)((h + i) % SLOTS);
    }
    return -1;
}

bool store_set(kv_store *s, const uint8_t *key, size_t klen, const uint8_t *value, size_t vlen) {
    if (klen < 1 || klen > 32 || vlen > 64) return false;
    int at = find(s, key, klen);
    if (at < 0) {
        if (s->count >= STORE_CAPACITY) return false;
        uint32_t h = store_key_hash(key, klen);
        for (uint32_t i = 0; i < SLOTS; i++) {
            uint32_t j = (h + i) % SLOTS;
            if (s->slots[j].state != USED) { at = (int)j; break; }
        }
        if (at < 0) return false;
        s->slots[at].state = USED;
        s->slots[at].klen = (uint8_t)klen;
        memcpy(s->slots[at].key, key, klen);
        s->count++;
    }
    s->slots[at].vlen = (uint8_t)vlen;
    memcpy(s->slots[at].value, value, vlen);
    return true;
}

bool store_get(const kv_store *s, const uint8_t *key, size_t klen, uint8_t *out, size_t *vlen) {
    int at = find(s, key, klen);
    if (at < 0) return false;
    memcpy(out, s->slots[at].value, s->slots[at].vlen);
    *vlen = s->slots[at].vlen;
    return true;
}

bool store_del(kv_store *s, const uint8_t *key, size_t klen) {
    int at = find(s, key, klen);
    if (at < 0) return false;
    s->slots[at].state = DELETED;
    s->count--;
    return true;
}
