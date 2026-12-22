#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *line = drv_hex(&n);
        uint8_t *out = (uint8_t *)malloc(n ? n : 1);
        size_t *lens = (size_t *)malloc((n + 1) * sizeof(size_t));
        int64_t k = csv_split(line, n, out, lens);
        if (k < 0) {
            printf("-1\n");
        } else {
            printf("%lld", (long long)k);
            size_t off = 0;
            for (int64_t j = 0; j < k; j++) {
                putchar(' ');
                drv_put_hex(out + off, lens[j]);
                off += lens[j];
            }
            printf("\n");
        }
        free(lens);
        free(out);
        free(line);
    }
    return 0;
}
