#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *p = drv_hex(&n);
        int64_t top = 0;
        int has = 0;
        int r = vm_run(p, n, &top, &has);
        if (r != 0) printf("err %d\n", r);
        else if (has) printf("ok %lld\n", (long long)top);
        else printf("ok -\n");
        free(p);
    }
    return 0;
}
