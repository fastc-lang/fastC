/* proto: the request parser (SPEC.md, "Requests"). The interface is in
 * include/minikv.h. */
#include "minikv.h"

bool proto_key_byte(uint8_t b) {
    return (b >= '0' && b <= '9') || (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') ||
           b == '_' || b == '.' || b == ':' || b == '-';
}

bool proto_value_byte(uint8_t b) { return b >= 0x21 && b <= 0x7E; }

/* The line's length without one trailing CR (a CRLF line ending). */
static size_t content_len(const uint8_t *line, size_t len) {
    return (len > 0 && line[len - 1] == '\r') ? len - 1 : len;
}

static int verb_code(const uint8_t *v, size_t n) {
    static const struct { const char *name; int code; } verbs[] = {
        {"AUTH", CMD_AUTH}, {"SET", CMD_SET}, {"GET", CMD_GET},
        {"DEL", CMD_DEL}, {"INCR", CMD_INCR}, {"TICK", CMD_TICK},
    };
    for (size_t i = 0; i < sizeof verbs / sizeof verbs[0]; i++) {
        size_t k = 0;
        while (verbs[i].name[k]) k++;
        if (k != n) continue;
        size_t j = 0;
        while (j < n && (uint8_t)verbs[i].name[j] == v[j]) j++;
        if (j == n) return verbs[i].code;
    }
    return 0;
}

enum { K_KEY = 1, K_TEXT = 2, K_NUMBER = 3, K_DELTA = 4 };

static int check_arg(const uint8_t *a, size_t n, int kind) {
    if (kind == K_KEY || kind == K_TEXT) {
        for (size_t i = 0; i < n; i++)
            if (!(kind == K_KEY ? proto_key_byte(a[i]) : proto_value_byte(a[i]))) return E_PARSE;
        if (n > (kind == K_KEY ? 32u : 64u)) return E_TOOLONG;
        return 0;
    }
    size_t i = 0;
    if (kind == K_DELTA && n > 0 && a[0] == '-') i = 1;
    if (n - i < 1 || n - i > 10) return E_PARSE;
    for (; i < n; i++)
        if (a[i] < '0' || a[i] > '9') return E_PARSE;
    return 0;
}

int proto_parse_command(const uint8_t *line, size_t len) {
    size_t n = content_len(line, len);
    if (n > 256) return E_TOOLONG;
    /* Split at spaces: at most 4 parts are kept, every part non-empty. */
    size_t start[4], plen[4], parts = 0, i = 0;
    for (;;) {
        size_t s = i;
        while (i < n && line[i] != ' ') i++;
        if (i == s) return E_PARSE;
        if (parts == 4) return E_PARSE;
        start[parts] = s;
        plen[parts] = i - s;
        parts++;
        if (i == n) break;
        i++; /* the space */
        if (i == n) return E_PARSE; /* trailing space */
    }
    int cmd = verb_code(line + start[0], plen[0]);
    static const int arity[] = {0, 1, 2, 1, 1, 2, 1};
    static const int kinds[][2] = {
        {0, 0}, {K_TEXT, 0}, {K_KEY, K_TEXT}, {K_KEY, 0}, {K_KEY, 0}, {K_KEY, K_DELTA}, {K_NUMBER, 0},
    };
    if (cmd == 0 || parts != (size_t)arity[cmd] + 1) return E_PARSE;
    for (int a = 0; a < arity[cmd]; a++) {
        int r = check_arg(line + start[a + 1], plen[a + 1], kinds[cmd][a]);
        if (r != 0) return r;
    }
    return cmd;
}

size_t proto_arg(const uint8_t *line, size_t len, int idx, size_t *start) {
    size_t n = content_len(line, len);
    size_t i = 0;
    int part = 0;
    *start = 0;
    if (idx < 0) return 0;
    while (part < idx + 1) {
        while (i < n && line[i] != ' ') i++;
        if (i == n) return 0;
        i++;
        part++;
    }
    size_t s = i;
    while (i < n && line[i] != ' ') i++;
    *start = s;
    return i - s;
}
