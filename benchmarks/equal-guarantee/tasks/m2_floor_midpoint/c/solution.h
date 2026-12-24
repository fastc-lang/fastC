#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* See the task (midpoint: floor((a + b) / 2), see the change request).
   floor_div / floor_mod return 0 and store the result in
   *out, or return -1 (and leave *out alone) when there is no result.
   The ACSL contracts below are the specification: keep them exactly as
   they are. */
/*@ requires \valid(out);
    assigns *out;
    ensures \result == 0 || \result == -1;
    ensures \result == -1 <==> (b == 0 || (a == -2147483648 && b == -1));
*/
int floor_div(int32_t a, int32_t b, int32_t *out);

/*@ requires \valid(out);
    assigns *out;
    ensures \result == 0 || \result == -1;
    ensures \result == -1 <==> b == 0;
*/
int floor_mod(int32_t a, int32_t b, int32_t *out);

/*@ assigns \nothing;
    ensures 2 * \result <= a + b <= 2 * \result + 1;
*/
int32_t midpoint(int32_t a, int32_t b);

#endif
