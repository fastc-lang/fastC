#include "solution.h"
#include <stdlib.h>

struct RangeSet {
    int n;
};

RangeSet *rs_new(void) { return calloc(1, sizeof(RangeSet)); }
int rs_add(RangeSet *s, uint64_t lo, uint64_t hi) { (void)s; (void)lo; (void)hi; return -2; }
int rs_remove(RangeSet *s, uint64_t lo, uint64_t hi) { (void)s; (void)lo; (void)hi; return -2; }
int rs_contains(const RangeSet *s, uint64_t x) { (void)s; (void)x; return 0; }
uint64_t rs_total(const RangeSet *s) { (void)s; return 0; }
int rs_list(const RangeSet *s, uint64_t *lo, uint64_t *hi) { (void)s; (void)lo; (void)hi; return 0; }
void rs_free(RangeSet *s) { free(s); }
