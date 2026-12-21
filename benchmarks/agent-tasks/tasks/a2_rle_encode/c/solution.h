#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* Run-length encode src[0..n) into dst as (count, byte) pairs. Each run of
   equal bytes becomes the pair (run length, byte); a run longer than 255 is
   split into runs of 255 and a remainder. dst has room for exactly cap
   bytes. Returns the number of bytes written, or -1 if the encoding needs
   more than cap bytes (never write past dst[cap - 1]). */
int64_t rle_encode(const uint8_t *src, size_t n, uint8_t *dst, size_t cap);

#endif
