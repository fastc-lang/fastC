#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Decode in[0..n) (see the task). On success write the bytes to out (it
   has room for n / 4 * 3 bytes) and return how many; return -1 if the
   input is not valid canonical base64. */
int64_t b64_decode(const uint8_t *in, size_t n, uint8_t *out);

#endif
