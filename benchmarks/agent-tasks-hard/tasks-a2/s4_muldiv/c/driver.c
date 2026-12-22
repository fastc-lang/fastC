#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        int64_t a = drv_i64(), num = drv_i64(), den = drv_i64();
        int mode = (int)drv_i64();
        int64_t r = 0;
        if (scale(a, num, den, mode, &r) == 0) printf("%lld\n", (long long)r);
        else printf("x\n");
    }
    return 0;
}
