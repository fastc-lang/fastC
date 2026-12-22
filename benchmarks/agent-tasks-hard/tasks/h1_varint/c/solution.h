#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Decode buf[0..len) as a sequence of unsigned LEB128 varints (see the
   task). On success write the values to out (it has room for len values)
   and return how many there are; return -1 if the input is invalid. */
int64_t decode_varints(const uint8_t *buf, size_t len, uint64_t *out);

#endif
