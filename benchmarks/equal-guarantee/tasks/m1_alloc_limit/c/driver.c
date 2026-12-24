#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        uint64_t c = drv_u64(), e = drv_u64(), h = drv_u64(), a = drv_u64(), l = drv_u64();
        printf("%lld\n", (long long)alloc_size(c, e, h, a, l));
    }
    return 0;
}
