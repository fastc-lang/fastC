#include "solution.h"

int64_t find_sorted(const int32_t *xs, size_t n, int32_t key) {
    size_t lo = 0, hi = n;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (xs[mid] == key) return (int64_t)mid;
        if (xs[mid] < key) lo = mid + 1; else hi = mid;
    }
    return -1;
}
