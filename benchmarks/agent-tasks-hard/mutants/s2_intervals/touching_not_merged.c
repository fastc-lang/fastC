#include "solution.h"
#include <stdlib.h>
#include <string.h>

#define CAP 16
#define TOP ((uint64_t)1 << 32)

struct RangeSet {
    int n;
    uint64_t lo[CAP], hi[CAP];
};

RangeSet *rs_new(void) { return calloc(1, sizeof(RangeSet)); }

/* Build the result in a scratch array of up to CAP + 2 ranges. */
static int commit(RangeSet *s, int n, const uint64_t *lo, const uint64_t *hi) {
    if (n > CAP) return -1;
    s->n = n;
    memcpy(s->lo, lo, (size_t)n * sizeof *lo);
    memcpy(s->hi, hi, (size_t)n * sizeof *hi);
    return n;
}

int rs_add(RangeSet *s, uint64_t lo, uint64_t hi) {
    if (lo > hi || hi > TOP) return -2;
    if (lo == hi) return s->n;
    uint64_t nl[CAP + 2], nh[CAP + 2];
    int n = 0, i = 0;
    while (i < s->n && s->hi[i] <= lo) { nl[n] = s->lo[i]; nh[n++] = s->hi[i]; i++; }
    uint64_t a = lo, b = hi;
    while (i < s->n && s->lo[i] <= hi) {
        if (s->lo[i] < a) a = s->lo[i];
        if (s->hi[i] > b) b = s->hi[i];
        i++;
    }
    nl[n] = a; nh[n++] = b;
    while (i < s->n) { nl[n] = s->lo[i]; nh[n++] = s->hi[i]; i++; }
    return commit(s, n, nl, nh);
}

int rs_remove(RangeSet *s, uint64_t lo, uint64_t hi) {
    if (lo > hi || hi > TOP) return -2;
    if (lo == hi) return s->n;
    uint64_t nl[CAP + 2], nh[CAP + 2];
    int n = 0;
    for (int i = 0; i < s->n; i++) {
        if (s->hi[i] <= lo || s->lo[i] >= hi) { nl[n] = s->lo[i]; nh[n++] = s->hi[i]; continue; }
        if (s->lo[i] < lo) { nl[n] = s->lo[i]; nh[n++] = lo; }
        if (s->hi[i] > hi) { nl[n] = hi; nh[n++] = s->hi[i]; }
        if (n > CAP) return -1;
    }
    return commit(s, n, nl, nh);
}

int rs_contains(const RangeSet *s, uint64_t x) {
    for (int i = 0; i < s->n; i++)
        if (s->lo[i] <= x && x < s->hi[i]) return 1;
    return 0;
}

uint64_t rs_total(const RangeSet *s) {
    uint64_t t = 0;
    for (int i = 0; i < s->n; i++) t += s->hi[i] - s->lo[i];
    return t;
}

int rs_list(const RangeSet *s, uint64_t *lo, uint64_t *hi) {
    for (int i = 0; i < s->n; i++) { lo[i] = s->lo[i]; hi[i] = s->hi[i]; }
    return s->n;
}

void rs_free(RangeSet *s) { free(s); }
