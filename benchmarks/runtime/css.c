#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main

static size_t allocations, releases, peak;
void *fc_custom_malloc(size_t n) {
    ++allocations;
    if (n > peak) peak = n;
    return malloc(n);
}
void *fc_custom_realloc(void *p, size_t n) { (void)p; (void)n; abort(); }
void fc_custom_free(void *p) { if (p) ++releases; free(p); }

static fc_slice_uint8_t load(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f || fseek(f, 0, SEEK_END)) abort();
    long size = ftell(f);
    if (size < 0 || fseek(f, 0, SEEK_SET)) abort();
    uint8_t *p = malloc((size_t)size + 1);
    if (!p || fread(p, 1, size, f) != (size_t)size || fclose(f)) abort();
    return (fc_slice_uint8_t){ .data = p, .len = (size_t)size };
}

#ifdef REFERENCE
static void normalize(fc_slice_uint8_t src, Str *out) {
    uint8_t *p = out->data.data;
    size_t n = 0, start = 0;
    for (size_t i = 0; i < src.len; ++i) {
        uint8_t b = src.data[i];
        if (b && b != '\r' && b != '\f') continue;
        if (i - start > out->data.cap - n) abort();
        memcpy(p + n, src.data + start, i - start);
        n += i - start;
        if ((b ? 1 : 3) > out->data.cap - n) abort();
        if (b) {
            if (b == '\r' && i + 1 < src.len && src.data[i + 1] == '\n') ++i;
            p[n++] = '\n';
        } else {
            memcpy(p + n, "\xef\xbf\xbd", 3);
            n += 3;
        }
        start = i + 1;
    }
    if (src.len - start > out->data.cap - n) abort();
    if (start < src.len) memcpy(p + n, src.data + start, src.len - start);
    out->data.len = n + (src.len - start);
}
#else
#define normalize css_normalize
#endif

int main(int argc, char **argv) {
    (void)argv;
    fc_slice_uint8_t input = load("input"), expected = load("expected");
    for (int run = 0; run <= (argc > 1 ? 21 : 0); ++run) {
        allocations = releases = peak = 0;
        Str out = str__with_cap(expected.len);
        uint64_t start = fc_time_monotonic_ns();
        normalize(input, &out);
        uint64_t end = fc_time_monotonic_ns();
        if (out.data.len != expected.len ||
            (expected.len && memcmp(out.data.data, expected.data, expected.len))) return 1;
        str__dispose(&out);
        if (peak != expected.len || allocations != (expected.len != 0) || releases != allocations)
            return 2;
        if (run) {
            if (!start || end <= start) return 3;
            printf("%llu %zu %zu\n", (unsigned long long)(end - start), allocations, peak);
        }
    }
    free(input.data);
    free(expected.data);
    return 0;
}
