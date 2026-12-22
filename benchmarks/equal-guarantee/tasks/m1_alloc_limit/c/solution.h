#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* The size of the allocation described in the task, or -1 (the limit is
   the parameter `limit`, see the task).
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires limit <= 281474976710656;
    assigns \nothing;
    ensures -1 <= \result <= limit;
*/
int64_t alloc_size(uint64_t count, uint64_t elem, uint64_t header, uint64_t align, uint64_t limit);

#endif
