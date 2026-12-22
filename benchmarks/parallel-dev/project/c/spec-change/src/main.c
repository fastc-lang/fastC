/* minikv: the program (SPEC.md). Owned by the maintainers: agents do not
 * edit this file. It reads requests from stdin, one per line, and calls
 * the four modules in the order SPEC.md gives. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "minikv.h"

static const uint8_t SECRET[] = "opensesame";

static void reply(const char *s) { fputs(s, stdout); fputc('\n', stdout); }

static void reply_value(const uint8_t *v, size_t n) {
    fputs("VALUE ", stdout);
    fwrite(v, 1, n, stdout);
    fputc('\n', stdout);
}

/* INCR's delta: `-` and a canonical number, or a canonical number (spec
 * change 1). Returns false when it is neither. */
static bool parse_delta(const uint8_t *d, size_t dlen, int64_t *out) {
    bool neg = dlen > 0 && d[0] == '-';
    int64_t mag = neg ? codec_parse_u32(d + 1, dlen - 1) : codec_parse_u32(d, dlen);
    if (mag < 0) return false;
    *out = neg ? -mag : mag;
    return true;
}

static void incr(kv_store *db, const uint8_t *key, size_t klen, const uint8_t *d, size_t dlen) {
    int64_t delta = 0;
    if (!parse_delta(d, dlen, &delta)) { reply("ERR PARSE"); return; }
    int64_t cur = 0;
    uint8_t val[64];
    size_t vlen = 0;
    if (store_get(db, key, klen, val, &vlen)) {
        cur = codec_parse_u32(val, vlen);
        if (cur < 0) { reply("ERR TYPE"); return; }
    }
    int64_t next = codec_apply_delta((uint32_t)cur, delta);
    if (next < 0) { reply("ERR RANGE"); return; }
    char text[16];
    int n = snprintf(text, sizeof text, "%lld", (long long)next);
    if (!store_set(db, key, klen, (const uint8_t *)text, (size_t)n)) { reply("ERR FULL"); return; }
    reply_value((const uint8_t *)text, (size_t)n);
}

static void handle(const uint8_t *line, size_t len, guard *g, kv_store *db) {
    if (guard_locked(g)) { reply("ERR LOCKED"); return; }
    int cmd = proto_parse_command(line, len);
    if (cmd == E_TOOLONG) { reply("ERR TOOLONG"); return; }
    if (cmd < 0) { reply("ERR PARSE"); return; }
    size_t s0 = 0, s1 = 0;
    size_t n0 = proto_arg(line, len, 0, &s0);
    size_t n1 = proto_arg(line, len, 1, &s1);
    const uint8_t *a0 = line + s0, *a1 = line + s1;
    if (cmd == CMD_TICK) {
        int64_t ms = codec_parse_u32(a0, n0);
        if (ms < 0) { reply("ERR PARSE"); return; }
        guard_tick(g, (uint32_t)ms);
        reply("OK");
        return;
    }
    int64_t delta;
    if (cmd == CMD_INCR && !parse_delta(a1, n1, &delta)) { reply("ERR PARSE"); return; }
    if (!guard_take(g)) { reply("ERR LIMIT"); return; }
    if (cmd == CMD_AUTH) {
        reply(guard_auth(g, a0, n0, SECRET, sizeof SECRET - 1) ? "OK" : "ERR AUTH");
        return;
    }
    if (!guard_authed(g)) { reply("ERR NOAUTH"); return; }
    switch (cmd) {
    case CMD_SET:
        reply(store_set(db, a0, n0, a1, n1) ? "OK" : "ERR FULL");
        break;
    case CMD_GET: {
        uint8_t val[64];
        size_t vlen = 0;
        if (store_get(db, a0, n0, val, &vlen)) reply_value(val, vlen);
        else reply("NOTFOUND");
        break;
    }
    case CMD_DEL:
        reply(store_del(db, a0, n0) ? "OK" : "NOTFOUND");
        break;
    case CMD_INCR:
        incr(db, a0, n0, a1, n1);
        break;
    default:
        reply("ERR PARSE");
    }
}

int main(void) {
    guard g;
    guard_init(&g);
    kv_store *db = store_new();
    if (!db) return 1;
    size_t cap = 512, len = 0;
    uint8_t *line = malloc(cap);
    if (!line) return 1;
    int c;
    bool pending = false;
    while ((c = getchar()) != EOF) {
        if (c == '\n') {
            handle(line, len, &g, db);
            len = 0;
            pending = false;
            continue;
        }
        if (len == cap) {
            uint8_t *bigger = realloc(line, cap * 2);
            if (!bigger) return 1;
            line = bigger;
            cap *= 2;
        }
        line[len++] = (uint8_t)c;
        pending = true;
    }
    if (pending) handle(line, len, &g, db);
    free(line);
    store_free(db);
    return 0;
}
