#include "solution.h"

struct Ring {
    int32_t *buf;
    uint32_t cap, head, len;
};

Ring *ring_new(uint32_t cap) {
    Ring *r = malloc(sizeof *r);
    if (!r) return NULL;
    r->buf = malloc(sizeof(int32_t) * cap);
    if (!r->buf) { free(r); return NULL; }
    r->cap = cap; r->head = 0; r->len = 0;
    return r;
}

void ring_free(Ring *r) {
    if (!r) return;
    free(r->buf);
    free(r);
}

bool ring_push(Ring *r, int32_t v) {
    if (r->len == r->cap) return false;
    r->buf[(r->head + r->len) % r->cap] = v;
    r->len++;
    return true;
}

bool ring_pop(Ring *r, int32_t *out) {
    if (r->len == 0) return false;
    *out = r->buf[r->head];
    r->head = (r->head + 1) % r->cap;
    r->len--;
    return true;
}

uint32_t ring_len(const Ring *r) { return r->len; }
