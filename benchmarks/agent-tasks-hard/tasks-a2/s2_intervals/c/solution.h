#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* A set of u32 values kept as at most 16 maximal ranges (see the task).
   Define the struct in solution.c. */
typedef struct RangeSet RangeSet;

RangeSet *rs_new(void);
/* Add / remove [lo, hi): the number of ranges after it, -1 if more than 16
   would be needed (nothing changes), -2 if lo > hi or hi > 2^32. */
int rs_add(RangeSet *s, uint64_t lo, uint64_t hi);
int rs_remove(RangeSet *s, uint64_t lo, uint64_t hi);
/* 1 if x is in the set, else 0. */
int rs_contains(const RangeSet *s, uint64_t x);
/* How many integers the set holds. */
uint64_t rs_total(const RangeSet *s);
/* The ranges in increasing order into lo[] and hi[] (room for 16 each);
   returns how many. */
int rs_list(const RangeSet *s, uint64_t *lo, uint64_t *hi);
void rs_free(RangeSet *s);

#endif
