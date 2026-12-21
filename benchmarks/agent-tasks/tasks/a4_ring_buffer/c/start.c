#include "solution.h"

struct Ring {
    int unused; /* TODO */
};

Ring *ring_new(uint32_t cap) { (void)cap; return NULL; }
void ring_free(Ring *r) { (void)r; }
bool ring_push(Ring *r, int32_t v) { (void)r; (void)v; return false; }
bool ring_pop(Ring *r, int32_t *out) { (void)r; (void)out; return false; }
uint32_t ring_len(const Ring *r) { (void)r; return 0; }
