#include "solution.h"

int64_t csv_split(const uint8_t *line, size_t n, uint8_t *out, size_t *lens) {
    size_t i = 0, w = 0;
    int64_t k = 0;
    for (;;) {
        size_t start = w;
        if (i < n && line[i] == '"') {
            i++;
            for (;;) {
                if (i >= n) return -1;
                if (line[i] == '"') {
                    if (i + 1 < n && line[i + 1] == '"') {
                        out[w++] = '"';
                        i += 2;
                        continue;
                    }
                    i++;
                    break;
                }
                out[w++] = line[i++];
            }
            lens[k++] = w - start;
            if (i == n) return k;
            if (line[i] != ',') return -1;
            i++;
        } else {
            while (i < n && line[i] != ',') {
                if (line[i] == '"') return -1;
                out[w++] = line[i++];
            }
            lens[k++] = w - start;
            if (i == n) return k;
            i++;
        }
    }
}
