/* Include C generated from examples/str_split_demo.fc. */
#define FC_CUSTOM_ALLOC
#define main generated_main
#include "generated.c"
#undef main

static size_t allocations, resizes, releases;
void *fc_custom_malloc(size_t n) { ++allocations; return malloc(n); }
void *fc_custom_realloc(void *p, size_t n) {
    if (p) ++resizes;
    else ++allocations;
    return realloc(p, n);
}
void fc_custom_free(void *p) { if (p) ++releases; free(p); }

static int check(uint8_t *input, size_t n, uint8_t delim) {
    Str s = { .data = { .data = input, .len = n, .cap = n } };
    allocations = resizes = releases = 0;
    Vec_Str parts = str__split(&s, delim);
    size_t pos = 0, count = 0, nonempty = 0;
    do {
        const uint8_t *start = input + pos;
        const uint8_t *sep = memchr(start, delim, n - pos);
        size_t len = (sep ? sep : input + n) - start;
        if (count >= parts.len) return 1;
        Str *part = &parts.data[count++];
        if (part->data.len != len || part->data.cap != len) return 2;
        if (len) {
            if (part->data.data == start || memcmp(part->data.data, start, len)) return 3;
            ++nonempty;
        }
        str__dispose(part);
        pos += len + 1;
    } while (pos <= n);
    if (count != parts.len || allocations != 1 + nonempty) return 4;
    /* Only the outer vector grows, starting with four slots. */
    size_t expected = 0;
    for (size_t cap = 4; cap < count; cap *= 2) ++expected;
    if (resizes != expected) return 5;
    vec__release_Str(&parts);
    return releases == allocations ? 0 : 6;
}

int main(void) {
    static const uint8_t alphabet[] = {0, ',', 'a', 255};
    uint8_t input[4096];
    for (size_t n = 0, limit = 1; n <= 7; ++n, limit *= 4) {
        for (size_t code = 0; code < limit; ++code) {
            for (size_t i = 0; i < n; ++i) input[i] = alphabet[(code >> (2 * i)) & 3];
            for (size_t d = 0; d < sizeof alphabet; ++d) {
                int rc = check(input, n, alphabet[d]);
                if (rc) return rc;
            }
        }
    }
    memset(input, 'a', sizeof input);
    if (check(input, sizeof input, ',')) return 7;
    return check(input, sizeof input, 'a');
}
