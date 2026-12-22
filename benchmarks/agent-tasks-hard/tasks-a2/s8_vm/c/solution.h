#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Run prog[0..n) (see the task): 0 on a normal end, with *has_top set to
   1 and *top to the top of the stack if it isn't empty (else *has_top 0);
   otherwise the error number (1 to 11). */
int vm_run(const uint8_t *prog, size_t n, int64_t *top, int *has_top);

#endif
