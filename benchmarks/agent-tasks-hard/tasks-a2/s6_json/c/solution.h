#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* 1 if s[0..n) is exactly one valid JSON text under the task's rules, else 0. */
int json_valid(const uint8_t *s, size_t n);

#endif
