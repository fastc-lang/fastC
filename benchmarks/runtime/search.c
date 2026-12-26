/* Validate binary strings, including empty needles and overlapping matches. */
#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main

/* The driver owns both input buffers. Search and the related predicates
   must not allocate, resize, or release anything, even on a miss. */
static _Noreturn void unexpected_allocator_call(const char *name) {
    fprintf(stderr, "unexpected fastC %s during search\n", name);
    exit(EXIT_FAILURE);
}
void *fc_custom_malloc(size_t n) { (void)n; unexpected_allocator_call("allocation"); }
void *fc_custom_realloc(void *p, size_t n) { (void)p; (void)n; unexpected_allocator_call("resize"); }
void fc_custom_free(void *p) { (void)p; unexpected_allocator_call("release"); }

#ifdef REFERENCE
/* Use libc to skip windows with the wrong final byte. Remember the
   last interior mismatch as in the fastC implementation. */
static fc_opt_size_t search(Str *h, Str *n) {
    size_t hn = h->data.len, nn = n->data.len;
    if (!nn) return (fc_opt_size_t){.has_value = true, .value = 0};
    if (nn > hn) return (fc_opt_size_t){0};
    const uint8_t *text = h->data.data, *pattern = n->data.data;
    size_t last = nn - 1, probe = 0, end = last;
    while (end < hn) {
        const uint8_t *p = memchr(text + end, pattern[last], hn - end);
        if (!p) break;
        end = (size_t)(p - text);
        size_t start = end - last;
        if (text[start + probe] == pattern[probe]) {
            size_t j = 0;
            while (j < last && text[start + j] == pattern[j]) ++j;
            if (j == last)
                return (fc_opt_size_t){.has_value = true, .value = start};
            probe = j;
        }
        ++end;
    }
    return (fc_opt_size_t){0};
}
#else
#define search str__find
#endif

static Str view(uint8_t *p, size_t n) {
    Str s = {0};
    s.data.data = p;
    s.data.len = s.data.cap = n;
    return s;
}

static void check(Str h, Str n) {
    size_t i = 0;
    while (i + n.data.len <= h.data.len &&
           memcmp(h.data.data + i, n.data.data, n.data.len)) ++i;
    fc_opt_size_t got = search(&h, &n);
    if (got.has_value != (i + n.data.len <= h.data.len) ||
        (got.has_value && got.value != i)) abort();
    if (str__contains_str(&h, &n) != got.has_value) abort();
    bool fits = h.data.len >= n.data.len;
    bool prefix = fits && !memcmp(h.data.data, n.data.data, n.data.len);
    bool suffix = fits && !memcmp(h.data.data + (h.data.len - n.data.len), n.data.data, n.data.len);
    if (str__starts_with(&h, &n) != prefix || str__ends_with(&h, &n) != suffix ||
        str__eq(&h, &n) != (prefix && h.data.len == n.data.len)) abort();
    if (n.data.len == 1) {
        fc_opt_size_t byte = str__byte_search(&h, n.data.data[0]);
        if (byte.has_value != got.has_value || (byte.has_value && byte.value != i)) abort();
    }
}

static Str binary(uint8_t *p, unsigned code) {
    size_t n = 0;
    while (code > 1) {
        p[n++] = (code & 1) ? 255 : 0;
        code >>= 1;
    }
    return view(p, n);
}

static uint8_t haystack[1024 * 1024];

/* Report every offset on the untimed pass. Subsequent passes return
   aggregate results so printing does not affect the measurements. */
static int stylesheet(const char *path, char *pattern) {
    FILE *f = fopen(path, "rb");
    if (!f || fseek(f, 0, SEEK_END)) abort();
    long size = ftell(f);
    if (size <= 0 || fseek(f, 0, SEEK_SET)) abort();
    size_t len = (size_t)size, width = strlen(pattern);
    uint8_t *data = malloc(len);
    if (!width || !data || fread(data, 1, len, f) != len) abort();
    fclose(f);
    Str needle = view((uint8_t *)pattern, width);
    for (size_t run = 0; run < 22; ++run) {
        size_t pos = 0, count = 0;
        uint64_t sum = 0;
        uint64_t start = run ? fc_time_monotonic_ns() : 0;
        while (pos < len) {
            Str text = view(data + pos, len - pos);
            fc_opt_size_t got = search(&text, &needle);
            if (!got.has_value) break;
            if (len - pos < width || got.value > len - pos - width) abort();
            pos += got.value;
            if (!run) printf("offset %zu\n", pos);
            sum += pos;
            ++count;
            pos += width;
        }
        if (!run) continue;
        uint64_t end = fc_time_monotonic_ns();
        if (!start || end <= start) abort();
        printf("%zu %llu %llu\n", count, (unsigned long long)sum,
               (unsigned long long)(end - start));
    }
    free(data);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 3) return stylesheet(argv[1], argv[2]);
    uint8_t h[9], n[64];
    n[0] = 0;
    Str empty = view(NULL, 0);
    if (str__byte_search(&empty, 0).has_value) abort();
    /* Delimiters in spare capacity are not part of the string. */
    memset(h, 'x', sizeof h);
    h[8] = 0;
    Str partial = view(h, 8);
    partial.data.cap = sizeof h;
    check(partial, view(n, 1));
    h[7] = 0;
    check(partial, view(n, 1));
    n[0] = 'x';
    n[1] = 0;
    h[7] = 'x';
    check(partial, view(n, 2));
    h[7] = 0;
    check(partial, view(n, 2));
    for (unsigned a = 1; a < 1024; ++a)
        for (unsigned b = 1; b < 128; ++b)
            check(binary(h, a), binary(n, b));
    /* Both endpoints match but an interior byte differs. */
    memset(haystack, 'a', sizeof haystack);
    memset(n, 'a', sizeof n);
    n[sizeof n - 2] = 'b';
    check(view(haystack, 4096), view(n, sizeof n));
    memcpy(haystack + 4096 - sizeof n, n, sizeof n);
    check(view(haystack, 4096), view(n, sizeof n));
    /* Each near-match fails at a different interior byte. The probe
       from the previous window must never skip the first real match. */
    for (size_t len = 3; len <= sizeof n; ++len) {
        for (size_t i = 0; i < len; ++i) n[i] = (uint8_t)(i * 17);
        size_t pos = 0;
        for (size_t j = 1; j + 1 < len; ++j) {
            memcpy(haystack + pos, n, len);
            haystack[pos + j] ^= 255;
            pos += len;
        }
        check(view(haystack, pos), view(n, len));
        memcpy(haystack + pos, n, len);
        check(view(haystack, pos + len), view(n, len));
    }
    for (size_t len = 1; len <= 64; len *= 8) {
        for (int shared = 0; shared < 4; ++shared) {
            memset(haystack, 'a', sizeof haystack);
            memset(n, shared ? 'a' : 'b', len);
            n[shared == 2 && len > 2 ? len - 2 : len - 1] = 'z';
            /* Frequent final bytes with the wrong preceding byte.
               Keep the first match late, including across the join. */
            if (shared == 3 && len > 1) {
                n[len - 2] = 'b';
                for (size_t i = 1; i < sizeof haystack; i += 2) haystack[i] = 'z';
            }
            Str text = view(haystack, sizeof haystack);
            Str needle = view(n, len);
            for (size_t run = 0; run < 22; ++run) {
                /* Move the first match each run. */
                size_t pos = sizeof haystack - (run + 1) * len;
                memcpy(haystack + pos, n, len);
                uint64_t start = fc_time_monotonic_ns();
                fc_opt_size_t got = search(&text, &needle);
                uint64_t end = fc_time_monotonic_ns();
                if (!got.has_value || got.value != pos || !start || end <= start) abort();
                if (run) printf("%zu %d %zu %llu\n", len, shared, pos + len,
                                (unsigned long long)(end - start));
            }
        }
    }
    return 0;
}
