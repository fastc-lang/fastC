#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* The size of the allocation described in the task, or -1.
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ assigns \nothing;
    ensures -1 <= \result <= 281474976710656;
*/
int64_t alloc_size(uint64_t count, uint64_t elem, uint64_t header, uint64_t align);

#endif
