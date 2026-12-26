#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main

static size_t allocations, resizes, releases, peak;
void *fc_custom_malloc(size_t n) {
    ++allocations;
    if (n > peak) peak = n;
    return malloc(n);
}
void *fc_custom_realloc(void *p, size_t n) {
    if (p) ++resizes;
    else ++allocations;
    if (n > peak) peak = n;
    return realloc(p, n);
}
void fc_custom_free(void *p) { if (p) ++releases; free(p); }

#ifdef _MSC_VER
#define NOINLINE __declspec(noinline)
#else
#define NOINLINE __attribute__((noinline))
#endif

#ifdef TRIM
static int whitespace(uint8_t b) {
    return b == ' ' || b == '\t' || b == '\r' || b == '\n';
}
#endif

static NOINLINE Vec_u8 copy_bytes(fc_slice_uint8_t s) {
#ifdef CONCAT
    size_t split = s.len / 3;
#endif
#ifdef REFERENCE
#ifdef TRIM
    while (s.len && whitespace(*s.data)) { ++s.data; --s.len; }
    while (s.len && whitespace(s.data[s.len - 1])) --s.len;
#endif
    Vec_u8 v = { .len = s.len, .cap = s.len };
    if (s.len) {
        v.data = fc_alloc_array(s.len, 1);
#ifdef CONCAT
        memcpy(v.data, s.data, split);
        memcpy(v.data + split, s.data + split, s.len - split);
#elif defined(UPPER)
        for (size_t i = 0; i < s.len; ++i) {
            uint8_t b = s.data[i];
            v.data[i] = b >= 'a' && b <= 'z' ? b - 'a' + 'A' : b;
        }
#else
        memcpy(v.data, s.data, s.len);
#endif
    }
    return v;
#elif defined(CONCAT)
    Str a = { .data = { .data = s.data, .len = split, .cap = split } };
    Str b = { .data = { .data = s.data + split, .len = s.len - split, .cap = s.len - split } };
    return str__concat_str(&a, &b).data;
#elif defined(FROM_BYTES)
    return str__from_bytes(s).data;
#elif defined(TRIM)
    Str src = { .data = { .data = s.data, .len = s.len, .cap = s.len } };
    return str__trim(&src).data;
#elif defined(UPPER)
    Str src = { .data = { .data = s.data, .len = s.len, .cap = s.len } };
    return str__to_upper(&src).data;
#else
    return vec__from_slice_u8(s);
#endif
}

int main(void) {
    static uint8_t input[32770];
    for (size_t i = 0; i < sizeof input; ++i) input[i] = (uint8_t)(197 * i);
    uint8_t *oracle = input;
#ifdef UPPER
    static uint8_t upper[sizeof input];
    memcpy(upper, input, sizeof input);
    for (size_t i = 0; i < sizeof upper; ++i)
        if (upper[i] >= 97 && upper[i] <= 122) upper[i] -= 32;
    oracle = upper;
#endif
    for (size_t n = 0; n <= 4096; ++n) {
        allocations = resizes = releases = peak = 0;
        size_t lo = 0, hi = n;
#ifdef TRIM
        input[0] = (n % 2) ? '\n' : ' ';
        if (n > 1) input[1] = (n % 3) ? '\r' : '\t';
        if (n > 2) input[n - 1] = (uint8_t)n;
#endif
        Vec_u8 v = copy_bytes((fc_slice_uint8_t){ .data = input, .len = n });
#ifdef TRIM
        while (lo < hi && whitespace(input[lo])) ++lo;
        while (lo < hi && whitespace(input[hi - 1])) --hi;
#endif
        size_t len = hi - lo;
        if (v.len != len || v.cap < len || peak < len) return 1;
#ifndef OLD_TRIM
        if (allocations != (len != 0)) return 1;
#if !defined(OLD_CONCAT) && !defined(OLD_UPPER)
        if (v.cap != len || peak != len || resizes) return 6;
#endif
#endif
        if (len && (v.data == input + lo || memcmp(v.data, oracle + lo, len))) return 2;
        vec__release_u8(&v);
        if (releases != allocations) return 3;
    }
    for (size_t n = 64; n <= sizeof input; n *= 8) {
        for (int run = 0; run <= 21; ++run) {
            allocations = resizes = releases = peak = 0;
            input[0] = (uint8_t)run;
            size_t size = n;
            uint8_t *expected = oracle;
#ifdef UPPER
            upper[0] = (uint8_t)run;
#endif
#ifdef TRIM
            size += 2;
            ++expected;
            input[0] = '\t';
            input[1] = (uint8_t)(run + 65);
            input[n] = 0;
            input[n + 1] = '\r';
#endif
            uint64_t start = fc_time_monotonic_ns();
            for (size_t i = 0; i < 8 * 1024 * 1024 / n; ++i) {
                Vec_u8 v = copy_bytes((fc_slice_uint8_t){ .data = input, .len = size });
                if (v.len != n || memcmp(v.data, expected, n)) return 4;
                vec__release_u8(&v);
            }
            uint64_t end = fc_time_monotonic_ns();
            if (!start || end <= start || releases != allocations) return 5;
            if (run) printf("%zu %llu %zu %zu %zu\n", n,
                (unsigned long long)(end - start), allocations, resizes, peak);
        }
    }
    return 0;
}
