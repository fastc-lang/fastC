#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* a * num / den, exactly, rounded by mode (see the task): 0 and the
   result in *out, or -1 (and *out untouched) when there is none.
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires \valid(out);
    assigns *out;
    ensures \result == 0 || \result == -1;
    ensures den == 0 ==> \result == -1;
*/
int scale(int64_t a, int64_t num, int64_t den, int mode, int64_t *out);

#endif
