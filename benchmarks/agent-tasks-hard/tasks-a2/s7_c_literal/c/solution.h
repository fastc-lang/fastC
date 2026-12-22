#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* The type (0 int, 1 unsigned int, 2 long, 3 unsigned long, 4 long long,
   5 unsigned long long) of the C integer constant s[0..n), with its value
   in *value; -1 if s is not one or has no type (see the task). */
int c_int_literal(const uint8_t *s, size_t n, uint64_t *value);

#endif
