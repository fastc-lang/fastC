#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *buf = drv_hex(&n);
        uint64_t *out = (uint64_t *)malloc((n ? n : 1) * sizeof(uint64_t));
        int64_t k = decode_varints(buf, n, out);
        if (k < 0) {
            printf("-1\n");
        } else {
            printf("%lld", (long long)k);
            for (int64_t i = 0; i < k; i++) printf(" %llu", (unsigned long long)out[i]);
            printf("\n");
        }
        free(out);
        free(buf);
    }
    return 0;
}
