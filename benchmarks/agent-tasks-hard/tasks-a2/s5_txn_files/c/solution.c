#include "solution.h"
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *with_suffix(const char *p, const char *suf) {
    size_t a = strlen(p), b = strlen(suf);
    char *s = malloc(a + b + 1);
    if (!s) return NULL;
    memcpy(s, p, a);
    memcpy(s + a, suf, b + 1);
    return s;
}

static int write_file(const char *path, const uint8_t *data, size_t len) {
    FILE *f = fopen(path, "wb");
    if (!f) return -1;
    int ok = fwrite(data, 1, len, f) == len;
    ok = (fclose(f) == 0) && ok;
    return ok ? 0 : -1;
}

/* Copy path to bak: 1 copied, 0 path absent, -1 error. */
static int backup(const char *path, const char *bak) {
    FILE *f = fopen(path, "rb");
    if (!f) return errno == ENOENT ? 0 : -1;
    uint8_t *buf = NULL;
    size_t len = 0, cap = 0;
    int ok = 1;
    for (;;) {
        if (len == cap) {
            cap = cap ? cap * 2 : 4096;
            uint8_t *nb = realloc(buf, cap);
            if (!nb) { ok = 0; break; }
            buf = nb;
        }
        size_t r = fread(buf + len, 1, cap - len, f);
        len += r;
        if (r == 0) { if (ferror(f)) ok = 0; break; }
    }
    fclose(f);
    if (ok) ok = write_file(bak, buf, len) == 0;
    free(buf);
    if (!ok) { remove(bak); return -1; }
    return 1;
}

int apply_batch(const char *const *paths, const uint8_t *const *datas, const size_t *lens, size_t n) {
    char **tmp = calloc(n ? n : 1, sizeof *tmp), **bak = calloc(n ? n : 1, sizeof *bak);
    int *had = calloc(n ? n : 1, sizeof *had);
    size_t made = 0, renamed = 0;
    int rc = -1;
    if (!tmp || !bak || !had) goto out;
    for (size_t i = 0; i < n; i++) {
        tmp[i] = with_suffix(paths[i], ".tmp");
        bak[i] = with_suffix(paths[i], ".bak");
        if (!tmp[i] || !bak[i]) goto undo;
    }
    for (; made < n; made++) {
        had[made] = backup(paths[made], bak[made]);
        if (had[made] < 0) { had[made] = 0; goto undo; }
        if (write_file(tmp[made], datas[made], lens[made]) != 0) { made++; goto undo; }
    }
    for (; renamed < n; renamed++)
        if (rename(tmp[renamed], paths[renamed]) != 0) goto undo;
    for (size_t i = 0; i < n; i++)
        if (had[i]) remove(bak[i]);
    rc = 0;
    goto out;
undo:
    for (size_t i = 0; i < renamed; i++) {
        if (had[i]) rename(bak[i], paths[i]);
        else remove(paths[i]);
    }
    for (size_t i = renamed; i < made; i++) {
        remove(tmp[i]);
        if (had[i]) remove(bak[i]);
    }
out:
    if (tmp) for (size_t i = 0; i < n; i++) free(tmp[i]);
    if (bak) for (size_t i = 0; i < n; i++) free(bak[i]);
    free(tmp);
    free(bak);
    free(had);
    return rc;
}
