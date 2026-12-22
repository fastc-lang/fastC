#include "solution.h"
#include <stdlib.h>

enum { SIZE0, SIZE, EXT, SIZE_LF, DATA, DATA_CR, DATA_LF, TLINE0, TLINE, TLINE_LF, END_LF, DONE, ERR };

struct Dechunker {
    int state;
    uint64_t limit, size, left, total, trailer;
};

Dechunker *dechunk_new(uint64_t limit) {
    Dechunker *d = calloc(1, sizeof(Dechunker));
    if (d) d->limit = limit;
    return d;
}

static int hexval(uint8_t c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

int dechunk_feed(Dechunker *d, const uint8_t *in, size_t n, uint8_t *out, size_t out_cap, size_t *out_len) {
    for (size_t i = 0; i < n && d->state != ERR; i++) {
        uint8_t c = in[i];
        int h = hexval(c);
        switch (d->state) {
        case SIZE0:
            if (h < 0) { d->state = ERR; break; }
            d->size = (uint64_t)h;
            d->state = SIZE;
            break;
        case SIZE:
            if (h >= 0) {
                d->size = d->size * 16 + (uint64_t)h;
                if (d->size > 0x7FFFFFFF) d->state = ERR;
            } else if (c == ';') d->state = EXT;
            else if (c == '\r') d->state = SIZE_LF;
            else if (c == '\n') { if (d->size == 0) d->state = TLINE0; else { d->left = d->size; d->state = DATA; } }
            else d->state = ERR;
            break;
        case EXT:
            if (c == '\r') d->state = SIZE_LF;
            else if (c == '\n') d->state = ERR;
            break;
        case SIZE_LF:
            if (c != '\n') d->state = ERR;
            else if (d->size == 0) d->state = TLINE0;
            else if (d->size > d->limit - d->total) d->state = ERR;
            else { d->left = d->size; d->state = DATA; }
            break;
        case DATA:
            if (*out_len >= out_cap) { d->state = ERR; break; }
            out[(*out_len)++] = c;
            d->total++;
            if (--d->left == 0) d->state = DATA_CR;
            break;
        case DATA_CR: d->state = c == '\r' ? DATA_LF : ERR; break;
        case DATA_LF: d->state = c == '\n' ? SIZE0 : ERR; break;
        case TLINE0:
            if (c == '\r') d->state = END_LF;
            else if (c == '\n') d->state = ERR;
            else d->state = ++d->trailer > 4096 ? ERR : TLINE;
            break;
        case TLINE:
            if (c == '\r') d->state = TLINE_LF;
            else if (c == '\n') d->state = ERR;
            else if (++d->trailer > 4096) d->state = ERR;
            break;
        case TLINE_LF: d->state = c == '\n' ? TLINE0 : ERR; break;
        case END_LF: d->state = c == '\n' ? DONE : ERR; break;
        case DONE: d->state = ERR; break;
        }
    }
    if (d->state == ERR) return -1;
    return d->state == DONE ? 1 : 0;
}

void dechunk_free(Dechunker *d) {
    free(d);
}
