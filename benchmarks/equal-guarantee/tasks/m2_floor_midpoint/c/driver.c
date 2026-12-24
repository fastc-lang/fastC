#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        int32_t a = (int32_t)drv_i64(), b = (int32_t)drv_i64();
        int32_t q = 12345, r = 12345;
        if (floor_div(a, b, &q) == 0) printf("%d ", q); else printf("x ");
        if (floor_mod(a, b, &r) == 0) printf("%d ", r); else printf("x ");
        printf("%d\n", midpoint(a, b));
    }
    return 0;
}
