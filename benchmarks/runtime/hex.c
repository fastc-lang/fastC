/* Compare both implementations with snprintf outside the timed loop. */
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
static void append(Str *s, uint64_t x, size_t width) {
#ifdef REFERENCE
    size_t count = 1;
    for (uint64_t t = x >> 4; t; t >>= 4) ++count;
    if (width > count) count = width;
    if (count > s->data.cap - s->data.len) abort();
    uint8_t *p = s->data.data + s->data.len;
    s->data.len += count;
    do {
        p[--count] = "0123456789abcdef"[x & 15];
        x >>= 4;
    } while (x);
    memset(p, '0', count);
#else
    str__push_hex_u64(s, x, width);
#endif
}

enum { TOTAL = 8 * 1024 * 1024 };
int main(void) {
    char expected[4097];
    const int widths[] = {0, 1, 2, 7, 8, 15, 16, 17, 64, 4096};
    for (size_t w = 0; w < sizeof widths / sizeof widths[0]; ++w) {
        for (unsigned bit = 0; bit <= 64; ++bit) {
            uint64_t x = bit == 64 ? UINT64_MAX : (UINT64_C(1) << bit);
            for (int k = 0; k < 3; ++k) {
                if (k == 1) --x;
                if (k == 2) x = UINT64_C(0x91ac42bd30ef5876) * (bit + 1);
                allocations = resizes = releases = peak = 0;
                int n = snprintf(expected, sizeof expected, "%0*" PRIx64, widths[w], x);
                if (n < 1 || n > 4096) return 1;
#ifdef REFERENCE
                Str s = str__with_cap(4097);
#else
                Str s = str__with_cap(1);
#endif
                s.data.data[0] = 0;
                s.data.len = 1;
                append(&s, x, widths[w]);
                if (s.data.len != 1 + (size_t)n || s.data.len > s.data.cap ||
                    s.data.data[0] || memcmp(s.data.data + 1, expected, n)) return 2;
                str__dispose(&s);
                if (allocations != 1 || releases != 1) return 6;
            }
        }
    }
    for (size_t n = 8; n <= 4096; n *= 8) {
        allocations = resizes = releases = peak = 0;
        Str s = str__with_cap(TOTAL);
        for (int run = 0; run <= 21; ++run) {
            uint64_t x = UINT64_C(0xfedcba98) + run;
            if (snprintf(expected, sizeof expected, "%0*" PRIx64, (int)n, x) != (int)n) return 3;
            s.data.len = 0;
            uint64_t start = fc_time_monotonic_ns();
            for (size_t i = 0; i < TOTAL / n; ++i) append(&s, x, n);
            uint64_t end = fc_time_monotonic_ns();
            if (!start || end <= start || s.data.len != TOTAL) return 4;
            for (size_t i = 0; i < TOTAL; i += n)
                if (memcmp(s.data.data + i, expected, n)) return 5;
            if (run) printf("%zu %llu %zu %zu %zu\n", n,
                (unsigned long long)(end - start), allocations, resizes, peak);
        }
        str__dispose(&s);
        if (releases != 1) return 7;
    }
    return 0;
}
