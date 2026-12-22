#include "solution.h"
#include <stdlib.h>

struct Dechunker {
    int state;
};

Dechunker *dechunk_new(uint64_t limit) {
    (void)limit;
    return calloc(1, sizeof(Dechunker));
}

int dechunk_feed(Dechunker *d, const uint8_t *in, size_t n, uint8_t *out, size_t out_cap, size_t *out_len) {
    (void)d;
    (void)in;
    (void)n;
    (void)out;
    (void)out_cap;
    (void)out_len;
    return -1;
}

void dechunk_free(Dechunker *d) {
    free(d);
}
