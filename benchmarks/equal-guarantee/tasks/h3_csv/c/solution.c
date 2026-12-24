#include "solution.h"

int64_t csv_split(const uint8_t *line, size_t n, uint8_t *out, size_t *lens) {
    size_t i = 0, w = 0;
    int64_t k = 0;
    /* Every field but the last ends at a ',' (consumed), so k <= i. */
    /*@ loop invariant 0 <= w <= i <= n;
        loop invariant 0 <= k <= i;
        loop assigns i, w, k, out[0 .. n - 1], lens[0 .. n];
        loop variant n - i;
    */
    for (;;) {
        size_t start = w;
        //@ ghost size_t i0 = i;
        if (i < n && line[i] == '"') {
            i++;
            /*@ loop invariant start <= w < i <= n;
                loop invariant i > i0;
                loop assigns i, w, out[0 .. n - 1];
                loop variant n - i;
            */
            for (;;) {
                if (i >= n) return -1;
                if (line[i] == '"') {
                    if (i + 1 < n && line[i + 1] == '"') {
                        out[w] = '"';
                        w++;
                        i += 2;
                        continue;
                    }
                    i++;
                    break;
                }
                out[w] = line[i];
                w++;
                i++;
            }
            if (k == INT64_MAX) return -1;
            lens[k] = w - start;
            k++;
            if (i == n) return k;
            if (line[i] != ',') return -1;
            i++;
            //@ assert i > i0;
            //@ assert k <= i;
        } else {
            /*@ loop invariant start <= w <= i <= n;
                loop invariant i >= i0;
                loop assigns i, w, out[0 .. n - 1];
                loop variant n - i;
            */
            while (i < n && line[i] != ',') {
                if (line[i] == '"') return -1;
                out[w] = line[i];
                w++;
                i++;
            }
            if (k == INT64_MAX) return -1;
            lens[k] = w - start;
            k++;
            if (i == n) return k;
            i++;
            //@ assert i > i0;
            //@ assert k <= i;
        }
    }
}
