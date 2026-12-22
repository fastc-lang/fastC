#include "solution.h"
#include "common.h"
#include <dirent.h>

static int count_fds(void) {
    DIR *d = opendir("/proc/self/fd");
    int n = 0;
    if (!d) return -1;
    while (readdir(d)) n++;
    closedir(d);
    return n;
}

int main(void) {
    int before = count_fds();
    while (drv_next_line()) {
        size_t k = (size_t)drv_u64();
        char **paths = calloc(k, sizeof *paths);
        uint8_t **datas = calloc(k, sizeof *datas);
        size_t *lens = calloc(k, sizeof *lens);
        for (size_t i = 0; i < k; i++) {
            size_t pn;
            uint8_t *p = drv_hex(&pn);
            paths[i] = malloc(pn + 1);
            memcpy(paths[i], p, pn);
            paths[i][pn] = 0;
            free(p);
            datas[i] = drv_hex(&lens[i]);
        }
        printf("%d\n", apply_batch((const char *const *)paths, (const uint8_t *const *)datas, lens, k));
        fflush(stdout);
        for (size_t i = 0; i < k; i++) { free(paths[i]); free(datas[i]); }
        free(paths);
        free(datas);
        free(lens);
    }
    printf("fds %d\n", count_fds() - before);
    return 0;
}
