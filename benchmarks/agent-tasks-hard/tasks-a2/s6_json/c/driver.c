#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *s = drv_hex(&n);
        printf("%s\n", json_valid(s, n) ? "ok" : "err");
        free(s);
    }
    return 0;
}
