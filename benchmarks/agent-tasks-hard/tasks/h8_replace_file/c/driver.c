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
        size_t pn, dn;
        uint8_t *p = drv_hex(&pn);
        uint8_t *data = drv_hex(&dn);
        char *path = (char *)malloc(pn + 1);
        memcpy(path, p, pn);
        path[pn] = 0;
        printf("%d\n", replace_file(path, data, dn));
        fflush(stdout);
        free(path);
        free(data);
        free(p);
    }
    printf("fds %d\n", count_fds() - before);
    return 0;
}
