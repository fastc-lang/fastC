#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        SeqWin w;
        seqwin_init(&w, (uint32_t)drv_u64());
        long long k = drv_i64();
        for (long long i = 0; i < k; i++) {
            if (i) putchar(' ');
            printf("%d", seqwin_offer(&w, (uint32_t)drv_u64()));
        }
        printf("\n");
    }
    return 0;
}
