#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* 1 if s[0..n) is exactly one valid JSON text under the task's rules, else 0.
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires n <= 9223372036854775807;
    requires \valid_read(s + (0 .. n - 1));
    assigns \nothing;
    ensures \result == 0 || \result == 1;
*/
int json_valid(const uint8_t *s, size_t n);

#endif
