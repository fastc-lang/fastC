#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* The type (0 int, 1 unsigned int, 2 long, 3 unsigned long, 4 long long,
   5 unsigned long long) of the C integer constant s[0..n), with its value
   in *value; -1 if s is not one or has no type (see the task).
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires n <= 9223372036854775807;
    requires \valid_read(s + (0 .. n - 1));
    requires \valid(value);
    requires \separated(s + (0 .. n - 1), value);
    assigns *value;
    ensures -1 <= \result <= 5;
*/
int c_int_literal(const uint8_t *s, size_t n, uint64_t *value);

#endif
