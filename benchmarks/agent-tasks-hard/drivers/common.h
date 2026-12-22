/* Shared by the hidden C drivers of benchmarks/agent-tasks-hard. Reads one
   case per line from stdin; fields are separated by one space; byte
   strings are hex ("-" for empty). Not shown to the agent. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *drv_line = NULL;
static size_t drv_cap = 0;
static char *drv_cur = NULL;

static int drv_next_line(void) {
    ssize_t n = getline(&drv_line, &drv_cap, stdin);
    if (n < 0) {
        free(drv_line);
        drv_line = NULL;
        return 0;
    }
    if (n > 0 && drv_line[n - 1] == '\n') drv_line[n - 1] = 0;
    drv_cur = drv_line;
    return 1;
}

static char *drv_tok(void) {
    while (*drv_cur == ' ') drv_cur++;
    char *s = drv_cur;
    while (*drv_cur && *drv_cur != ' ') drv_cur++;
    if (*drv_cur) *drv_cur++ = 0;
    return s;
}

static int drv_hexval(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    return c - 'a' + 10;
}

/* Exactly-sized heap copy (so ASan catches any read past the end); *n is
   the length. Never NULL. */
static uint8_t *drv_hex(size_t *n) {
    char *t = drv_tok();
    size_t len = strcmp(t, "-") == 0 ? 0 : strlen(t) / 2;
    uint8_t *b = (uint8_t *)malloc(len ? len : 1);
    for (size_t i = 0; i < len; i++) b[i] = (uint8_t)(drv_hexval(t[2 * i]) * 16 + drv_hexval(t[2 * i + 1]));
    *n = len;
    return b;
}

static unsigned long long drv_u64(void) { return strtoull(drv_tok(), NULL, 10); }
static long long drv_i64(void) { return strtoll(drv_tok(), NULL, 10); }

static void drv_put_hex(const uint8_t *b, size_t n) {
    if (n == 0) { fputs("-", stdout); return; }
    for (size_t i = 0; i < n; i++) printf("%02x", b[i]);
}
