#include "solution.h"
#include <stdlib.h>

struct RingLog {
    size_t cap;
};

RingLog *rl_new(size_t cap) {
    RingLog *l = calloc(1, sizeof(RingLog));
    if (l) l->cap = cap;
    return l;
}
int rl_push(RingLog *l, const uint8_t *rec, size_t n) { (void)l; (void)rec; (void)n; return -1; }
long rl_pop(RingLog *l, uint8_t *out) { (void)l; (void)out; return -1; }
size_t rl_count(const RingLog *l) { (void)l; return 0; }
size_t rl_used(const RingLog *l) { (void)l; return 0; }
void rl_free(RingLog *l) { free(l); }
