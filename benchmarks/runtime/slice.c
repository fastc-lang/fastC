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

static NOINLINE Vec_u8 copy_bytes(fc_slice_uint8_t s) {
#ifdef CONCAT
    size_t split = s.len / 3;
#endif
#ifdef REFERENCE
    Vec_u8 v = { .len = s.len, .cap = s.len };
    if (s.len) {
        v.data = fc_alloc_array(s.len, 1);
#ifdef CONCAT
        memcpy(v.data, s.data, split);
        memcpy(v.data + split, s.data + split, s.len - split);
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
#else
    return vec__from_slice_u8(s);
#endif
}

int main(void) {
    static uint8_t input[32768];
    for (size_t i = 0; i < sizeof input; ++i) input[i] = (uint8_t)(197 * i);
    for (size_t n = 0; n <= 4096; ++n) {
        allocations = resizes = releases = peak = 0;
        Vec_u8 v = copy_bytes((fc_slice_uint8_t){ .data = input, .len = n });
        if (v.len != n || v.cap < n || peak < n || allocations != (n != 0)) return 1;
#ifndef OLD_CONCAT
        if (v.cap != n || peak != n || resizes) return 6;
#endif
        if (n && (v.data == input || memcmp(v.data, input, n))) return 2;
        vec__release_u8(&v);
        if (releases != allocations) return 3;
    }
    for (size_t n = 64; n <= sizeof input; n *= 8) {
        for (int run = 0; run <= 21; ++run) {
            allocations = resizes = releases = peak = 0;
            input[0] = (uint8_t)run;
            uint64_t start = fc_time_monotonic_ns();
            for (size_t i = 0; i < 8 * 1024 * 1024 / n; ++i) {
                Vec_u8 v = copy_bytes((fc_slice_uint8_t){ .data = input, .len = n });
                if (v.len != n || memcmp(v.data, input, n)) return 4;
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
