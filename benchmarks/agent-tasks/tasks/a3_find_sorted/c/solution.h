#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* xs[0..n) is sorted in ascending order (duplicates possible). Return the
   index of an element equal to key, or -1 if there is none. It must take
   O(log n) steps (binary search). */
int64_t find_sorted(const int32_t *xs, size_t n, int32_t key);

#endif
