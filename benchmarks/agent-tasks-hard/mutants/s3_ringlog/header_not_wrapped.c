#include "solution.h"
#include <stdlib.h>

struct RingLog {
    uint8_t *buf;
    size_t cap, head, used, count;
};

RingLog *rl_new(size_t cap) {
    RingLog *l = calloc(1, sizeof(RingLog));
    if (!l) return NULL;
    l->buf = malloc(cap);
    if (!l->buf) { free(l); return NULL; }
    l->cap = cap;
    return l;
}

static uint8_t at(const RingLog *l, size_t off) { return l->buf[(l->head + off) % l->cap]; }

static size_t first_len(const RingLog *l) { return ((size_t)at(l, 0) << 8) | at(l, 1); }

static void drop(RingLog *l) {
    size_t n = first_len(l) + 2;
    l->head = (l->head + n) % l->cap;
    l->used -= n;
    l->count--;
}

int rl_push(RingLog *l, const uint8_t *rec, size_t n) {
    if (n == 0 || n > 65535 || n + 2 > l->cap) return -1;
    int dropped = 0;
    while (l->used + n + 2 > l->cap) { drop(l); dropped++; }
    size_t tail = (l->head + l->used) % l->cap;
    l->buf[tail] = (uint8_t)(n >> 8);
    l->buf[tail + 1 < l->cap ? tail + 1 : tail] = (uint8_t)n;
    for (size_t i = 0; i < n; i++) l->buf[(tail + 2 + i) % l->cap] = rec[i];
    l->used += n + 2;
    l->count++;
    return dropped;
}

long rl_pop(RingLog *l, uint8_t *out) {
    if (l->count == 0) return -1;
    size_t n = first_len(l);
    for (size_t i = 0; i < n; i++) out[i] = at(l, 2 + i);
    drop(l);
    return (long)n;
}

size_t rl_count(const RingLog *l) { return l->count; }
size_t rl_used(const RingLog *l) { return l->used; }

void rl_free(RingLog *l) {
    if (l) free(l->buf);
    free(l);
}
