#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *in = drv_hex(&n);
        size_t cap = n / 4 * 3;
        uint8_t *out = (uint8_t *)malloc(cap ? cap : 1);
        int64_t k = b64_decode(in, n, out);
        if (k < 0) {
            printf("-1\n");
        } else {
            drv_put_hex(out, (size_t)k);
            printf("\n");
        }
        free(out);
        free(in);
    }
    return 0;
}
