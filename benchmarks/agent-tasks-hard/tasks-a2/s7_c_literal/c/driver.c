#include "solution.h"
#include "common.h"

static const char *names[6] = {"int", "unsigned_int", "long", "unsigned_long", "long_long", "unsigned_long_long"};

int main(void) {
    while (drv_next_line()) {
        size_t n;
        uint8_t *s = drv_hex(&n);
        uint64_t v = 0;
        int t = c_int_literal(s, n, &v);
        if (t < 0 || t > 5) printf("err\n");
        else printf("%llu %s\n", (unsigned long long)v, names[t]);
        free(s);
    }
    return 0;
}
