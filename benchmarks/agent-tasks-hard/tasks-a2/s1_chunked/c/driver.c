#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        uint64_t limit = drv_u64();
        size_t n;
        uint8_t *data = drv_hex(&n);
        char *sp = drv_tok();
        size_t *pts = malloc((strlen(sp) + 2) * sizeof *pts);
        size_t k = 0;
        if (strcmp(sp, "-") != 0) {
            for (char *t = strtok(sp, ","); t; t = strtok(NULL, ",")) pts[k++] = strtoull(t, NULL, 10);
        }
        pts[k++] = n;
        uint8_t *out = (uint8_t *)malloc(limit ? limit : 1);
        size_t out_len = 0;
        Dechunker *d = dechunk_new(limit);
        int r = 0;
        size_t prev = 0;
        for (size_t j = 0; j < k; j++) {
            size_t end = pts[j] < prev ? prev : pts[j];
            r = dechunk_feed(d, data + prev, end - prev, out, limit, &out_len);
            prev = end;
        }
        dechunk_free(d);
        if (r < 0) printf("err\n");
        else if (r == 0) printf("more\n");
        else { printf("ok "); drv_put_hex(out, out_len); printf("\n"); }
        free(out);
        free(pts);
        free(data);
    }
    return 0;
}
