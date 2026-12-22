#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *buf = drv_hex(&n);
        printf("%lld\n", (long long)tlv_count(buf, n));
        free(buf);
    }
    return 0;
}
