#include "solution.h"

#define LIMIT ((uint64_t)1 << 48)

int64_t alloc_size(uint64_t count, uint64_t elem, uint64_t header, uint64_t align) {
    if (align == 0 || align > 4096 || (align & (align - 1)) != 0) return -1;
    if (header > LIMIT) return -1;
    uint64_t h = (header + align - 1) & ~(align - 1);
    if (elem != 0 && count > (LIMIT - h) / elem) return -1;
    uint64_t t = h + count * elem;
    t = (t + align - 1) & ~(align - 1);
    if (t > LIMIT) return -1;
    return (int64_t)t;
}
