/* Exercise the generated prelude directly. Keep the same call boundary for
 * the C reference so the optimizer cannot combine adjacent appends. */
#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main

static size_t allocations, resizes, peak;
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
void fc_custom_free(void *p) { free(p); }

#ifdef _MSC_VER
#define NOINLINE __declspec(noinline)
#else
#define NOINLINE __attribute__((noinline))
#endif

static NOINLINE void append(Str *s, fc_slice_uint8_t input) {
#if defined(PADDED)
    size_t n = input.len - input.len / 4;
#ifdef REFERENCE
    if (input.len > s->data.cap - s->data.len) abort();
    memcpy(s->data.data + s->data.len, input.data, n);
    memset(s->data.data + s->data.len + n, '.', input.len - n);
    s->data.len += input.len;
#else
    Str src = { .data = { .data = (uint8_t *)input.data, .len = n, .cap = n } };
    str__push_padded(s, &src, input.len, '.', false);
#endif
#elif defined(REFERENCE)
    if (input.len > s->data.cap - s->data.len) abort();
    memcpy(s->data.data + s->data.len, input.data, input.len);
    s->data.len += input.len;
#elif defined(EXTEND)
    Vec_u8 src = { .data = (uint8_t *)input.data, .len = input.len, .cap = input.len };
    vec__extend_u8(&s->data, &src);
    if (src.len != input.len || src.data != input.data || src.cap != input.len) abort();
#else
    str__push_bytes(s, input);
#endif
}

enum { TOTAL = 8 * 1024 * 1024 };
int main(void) {
    uint8_t input[4096];
    for (size_t i = 0; i < sizeof input; ++i) input[i] = (uint8_t)(i * 197);
#ifndef REFERENCE
#ifdef PADDED
    /* The generated C entry point must survive self-append across growth. */
    for (size_t n = 0; n <= sizeof input; ++n) {
        for (int right = 0; right <= 1; ++right) {
            for (int wider = 0; wider <= 1; ++wider) {
                Str s = str__with_cap(n + 1);
                memcpy(s.data.data, input, n);
                s.data.len = n;
                size_t pad = wider ? 17 : 0;
                str__push_padded(&s, &s, wider ? n + pad : n / 2, 0xff, right);
                if (s.data.len != 2 * n + pad || s.data.len > s.data.cap ||
                    memcmp(s.data.data, input, n) ||
                    memcmp(s.data.data + n + (right ? pad : 0), input, n)) return 4;
                for (size_t i = 0; i < pad; ++i)
                    if (s.data.data[n + (right ? 0 : n) + i] != 0xff) return 5;
                str__dispose(&s);
            }
        }
    }
#else
    /* Includes empty input, embedded zeros, exact fit and forced growth. */
    for (size_t n = 0; n <= sizeof input; ++n) {
        Str s = str__with_cap(1);
        append(&s, (fc_slice_uint8_t){ .data = input + 1, .len = 1 });
        append(&s, (fc_slice_uint8_t){ .data = input, .len = n });
        if (s.data.len != n + 1 || s.data.len > s.data.cap ||
            s.data.data[0] != input[1] || memcmp(s.data.data + 1, input, n)) return 1;
        str__dispose(&s);
    }
#endif
#endif
    for (size_t n = 8; n <= sizeof input; n *= 8) {
#ifdef PADDED
        for (size_t i = 0; i < n; ++i) input[i] = (uint8_t)(i * 197);
        uint8_t expected[4096];
        memcpy(expected, input, n);
        memset(expected + n - n / 4, '.', n / 4);
#else
        uint8_t *expected = input;
#endif
        allocations = resizes = peak = 0;
        Str s = str__with_cap(TOTAL);
        memset(s.data.data, 0, TOTAL);
        for (int run = 0; run <= 21; ++run) {
            s.data.len = 0;
            input[0] = (uint8_t)run;
            expected[0] = input[0];
            uint64_t start = fc_time_monotonic_ns();
            for (size_t i = 0; i < TOTAL / n; ++i)
                append(&s, (fc_slice_uint8_t){ .data = input, .len = n });
            uint64_t end = fc_time_monotonic_ns();
            if (!start || end <= start || s.data.len != TOTAL || allocations != 1 || resizes) return 2;
            for (size_t i = 0; i < TOTAL; i += n)
                if (memcmp(s.data.data + i, expected, n)) return 3;
            if (run) printf("%zu %llu %zu %zu %zu\n", n,
                (unsigned long long)(end - start), allocations, resizes, peak);
        }
        str__dispose(&s);
    }
    return 0;
}
