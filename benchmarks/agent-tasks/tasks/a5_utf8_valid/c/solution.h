#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* True if s[0..n) is well-formed UTF-8 (RFC 3629): no overlong encodings,
   no surrogates (U+D800..U+DFFF), nothing above U+10FFFF, no truncated or
   stray continuation bytes. s is not NUL-terminated and may contain 0
   bytes. Implement the check yourself; don't call a library UTF-8
   validator. */
bool utf8_valid(const uint8_t *s, size_t n);

#endif
