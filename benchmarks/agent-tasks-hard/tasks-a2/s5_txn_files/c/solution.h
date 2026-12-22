#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Write n files all-or-nothing (see the task): file i is paths[i] with
   contents datas[i][0..lens[i]). 0 on success, -1 on failure. */
int apply_batch(const char *const *paths, const uint8_t *const *datas, const size_t *lens, size_t n);

#endif
