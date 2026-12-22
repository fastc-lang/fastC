#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* See the task. floor_div / floor_mod return 0 and store the result in
   *out, or return -1 (and leave *out alone) when there is no result. */
int floor_div(int32_t a, int32_t b, int32_t *out);
int floor_mod(int32_t a, int32_t b, int32_t *out);
int32_t midpoint(int32_t a, int32_t b);

#endif
