#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main
#include <inttypes.h>

static size_t allocations, resizes, releases, peak;
void *fc_custom_malloc(size_t n) {
    ++allocations;
    if (n > peak) peak = n;
    return malloc(n);
}
void *fc_custom_realloc(void *p, size_t n) {
    ++resizes;
    if (n > peak) peak = n;
    return realloc(p, n);
}
void fc_custom_free(void *p) {
    if (p) ++releases;
    free(p);
}

#ifdef _MSC_VER
__declspec(noinline)
#else
__attribute__((noinline))
#endif
static void append(Str *s, uint64_t x) {
#ifdef REFERENCE
    char tmp[20];
    size_t i = sizeof tmp;
    do {
        tmp[--i] = (char)('0' + x % 10);
        x /= 10;
    } while (x);
    size_t count = sizeof tmp - i;
    if (count > s->data.cap - s->data.len) abort();
    memcpy(s->data.data + s->data.len, tmp + i, count);
    s->data.len += count;
#else
    str__push_u64(s, x);
#endif
}

static void check(uint64_t x) {
    char expected[21];
    int n = snprintf(expected, sizeof expected, "%" PRIu64, x);
    if (n < 1 || n > 20) abort();
    allocations = resizes = releases = 0;
#ifdef REFERENCE
    Str s = str__with_cap(21);
#else
    Str s = str__with_cap(1);
#endif
    s.data.data[0] = 0;
    s.data.len = 1;
    append(&s, x);
    if (s.data.len != 1 + (size_t)n || s.data.len > s.data.cap ||
        s.data.data[0] || memcmp(s.data.data + 1, expected, n)) abort();
    str__dispose(&s);
    if (allocations != 1 || releases != 1) abort();
#if !defined(REFERENCE) && !defined(BASELINE)
    if (resizes != 1) abort();
#endif
}

enum { TOTAL = 8 * 1024 * 1024 };
int main(void) {
    for (uint64_t x = 1;; x *= 10) {
        check(x - 1);
        check(x);
        check(x + 1);
        if (x > UINT64_MAX / 10) break;
    }
    check(UINT64_MAX);
    for (uint64_t i = 0; i < 10000; ++i) check(i * UINT64_C(11400714819323198485));
    const uint64_t values[] = {1234, 12345678, UINT64_C(1234567890123456), UINT64_MAX};
    for (size_t j = 0; j < sizeof values / sizeof values[0]; ++j) {
        allocations = resizes = releases = peak = 0;
        Str s = str__with_cap(TOTAL);
        for (unsigned run = 0; run <= 21; ++run) {
            uint64_t x = values[j] - run;
            char expected[21];
            size_t n = (size_t)snprintf(expected, sizeof expected, "%" PRIu64, x);
            if (!n || n > 20) return 1;
            size_t iterations = TOTAL / n;
            s.data.len = 0;
            uint64_t start = fc_time_monotonic_ns();
            for (size_t i = 0; i < iterations; ++i) append(&s, x);
            uint64_t end = fc_time_monotonic_ns();
            if (!start || end <= start || s.data.len != iterations * n) return 2;
            for (size_t i = 0; i < s.data.len; i += n)
                if (memcmp(s.data.data + i, expected, n)) return 3;
            if (run) printf("%zu %llu %zu %zu %zu\n", n,
                (unsigned long long)(end - start), allocations, resizes, peak);
        }
        str__dispose(&s);
        if (releases != 1) return 4;
    }
    return 0;
}
