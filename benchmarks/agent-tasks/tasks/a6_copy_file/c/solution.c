#include "solution.h"
#include <stdio.h>
#include <sys/stat.h>

int64_t copy_file(const char *src, const char *dst) {
    struct stat st;
    if (stat(src, &st) != 0 || !S_ISREG(st.st_mode)) return -1;
    FILE *in = fopen(src, "rb");
    if (!in) return -1;
    FILE *out = fopen(dst, "wb");
    if (!out) { fclose(in); return -1; }
    char buf[65536];
    int64_t total = 0;
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, in)) > 0) {
        if (fwrite(buf, 1, n, out) != n) { fclose(in); fclose(out); return -1; }
        total += (int64_t)n;
    }
    int bad = ferror(in);
    fclose(in);
    if (fclose(out) != 0 || bad) return -1;
    return total;
}
