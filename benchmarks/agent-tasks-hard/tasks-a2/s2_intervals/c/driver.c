#include "solution.h"
#include "common.h"

int main(void) {
    while (drv_next_line()) {
        long long k = drv_i64();
        RangeSet *s = rs_new();
        for (long long i = 0; i < k; i++) {
            char *t = drv_tok();
            char op = t[0];
            unsigned long long a = 0, b = 0;
            if (op == 'a' || op == 'r') sscanf(t + 2, "%llu:%llu", &a, &b);
            else if (op == 'c') sscanf(t + 2, "%llu", &a);
            if (op == 'a') printf("%d ", rs_add(s, a, b));
            else if (op == 'r') printf("%d ", rs_remove(s, a, b));
            else if (op == 'c') printf("%d ", rs_contains(s, a));
            else printf("%llu ", (unsigned long long)rs_total(s));
        }
        uint64_t *lo = malloc(16 * sizeof(uint64_t)), *hi = malloc(16 * sizeof(uint64_t));
        int n = rs_list(s, lo, hi);
        printf("|");
        if (n == 0) printf(" -");
        for (int i = 0; i < n; i++) printf("%s%llu-%llu", i ? "," : " ", (unsigned long long)lo[i], (unsigned long long)hi[i]);
        printf("\n");
        free(lo);
        free(hi);
        rs_free(s);
    }
    return 0;
}
