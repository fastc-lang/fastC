#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t cap = (size_t)drv_u64();
        long long k = drv_i64();
        RingLog *l = rl_new(cap);
        uint8_t *out = malloc(65535);
        for (long long i = 0; i < k; i++) {
            if (i) putchar(' ');
            char *t = drv_tok();
            if (t[0] == 'p') {
                char *h = t + 2;
                size_t n = strcmp(h, "-") == 0 ? 0 : strlen(h) / 2;
                uint8_t *rec = malloc(n ? n : 1);
                for (size_t j = 0; j < n; j++) rec[j] = (uint8_t)(drv_hexval(h[2 * j]) * 16 + drv_hexval(h[2 * j + 1]));
                printf("%d", rl_push(l, rec, n));
                free(rec);
            } else if (t[0] == 'o') {
                long r = rl_pop(l, out);
                if (r < 0) printf("e");
                else drv_put_hex(out, (size_t)r);
            } else {
                printf("%zu:%zu", rl_count(l), rl_used(l));
            }
        }
        printf("\n");
        free(out);
        rl_free(l);
    }
    return 0;
}
