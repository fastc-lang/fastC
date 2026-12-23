#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* A streaming chunked-body decoder (see the task). Define the struct in
   solution.c. */
typedef struct Dechunker Dechunker;

/* A new decoder with the given limit on decoded data; NULL if out of memory. */
Dechunker *dechunk_new(uint64_t limit);

/* Feed in[0..n) (n may be 0). Decoded data is appended to out, which holds
   out_cap bytes (out_cap is the limit) and of which *out_len are used;
   *out_len is updated. Returns 1 when the message is complete, 0 when more
   input is needed, -1 on an error (and on every later call). */
int dechunk_feed(Dechunker *d, const uint8_t *in, size_t n, uint8_t *out, size_t out_cap, size_t *out_len);

void dechunk_free(Dechunker *d);

#endif
