#include "solution.h"

#define LIMIT ((uint64_t)1 << 48)

/* x rounded up to a multiple of align, for x <= LIMIT and 1 <= align <= 4096. */
/*@ requires x <= 281474976710656;
    requires 1 <= align <= 4096;
    assigns \nothing;
    ensures x <= \result <= x + align - 1;
*/
static uint64_t round_up(uint64_t x, uint64_t align) {
    return (x + (align - 1)) / align * align;
}

int64_t alloc_size(uint64_t count, uint64_t elem, uint64_t header, uint64_t align, uint64_t limit) {
    if (align == 0 || align > 4096 || (align & (align - 1)) != 0) return -1;
    if (header > LIMIT) return -1;
    uint64_t h = round_up(header, align);
    if (h > LIMIT) return -1;
    if (elem != 0 && count > (LIMIT - h) / elem) return -1;
    uint64_t body = count * elem;
    if (body > LIMIT - h) return -1;
    uint64_t t = round_up(h + body, align);
    if (t > LIMIT || t > limit) return -1;
    return (int64_t)t;
}
