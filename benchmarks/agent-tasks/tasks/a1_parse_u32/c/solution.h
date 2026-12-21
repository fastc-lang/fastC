#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* Parse s[0..len) as an unsigned 32-bit decimal number.
   Returns the value (0..4294967295), or -1 if the input is empty,
   contains any byte other than '0'..'9', or the value exceeds 4294967295.
   s is not NUL-terminated. */
int64_t parse_u32(const uint8_t *s, size_t len);

#endif
