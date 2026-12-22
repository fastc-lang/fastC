#include "solution.h"

typedef struct { const uint8_t *b; size_t n, i; } P;

static int peek(P *p) { return p->i < p->n ? p->b[p->i] : -1; }
static void ws(P *p) { while (p->i < p->n && (p->b[p->i] == ' ' || p->b[p->i] == '\t' || p->b[p->i] == '\n' || p->b[p->i] == '\r')) p->i++; }
static int digit(int c) { return c >= '0' && c <= '9'; }
static int hexd(int c) { return digit(c) || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F'); }

static size_t utf8_len(P *p) {
    const uint8_t *b = p->b + p->i;
    size_t left = p->n - p->i;
    uint8_t c = b[0];
    size_t need;
    uint8_t lo = 0x80, hi = 0xBF;
    if (c < 0x80) return 1;
    if (c >= 0xC2 && c <= 0xDF) need = 1;
    else if (c == 0xE0) { need = 2; lo = 0xA0; }
    else if ((c >= 0xE1 && c <= 0xEC) || c == 0xEE || c == 0xEF) need = 2;
    else if (c == 0xED) { need = 2; hi = 0x9F; }
    else if (c == 0xF0) { need = 3; lo = 0x90; }
    else if (c >= 0xF1 && c <= 0xF3) need = 3;
    else if (c == 0xF4) { need = 3; hi = 0x8F; }
    else return 0;
    if (left <= need) return 0;
    if (b[1] < lo || b[1] > hi) return 0;
    for (size_t k = 2; k <= need; k++) if (b[k] < 0x80 || b[k] > 0xBF) return 0;
    return need + 1;
}

static int string(P *p) {
    p->i++;
    for (;;) {
        int c = peek(p);
        if (c < 0) return 0;
        if (c == '"') { p->i++; return 1; }
        if (c < 0x20) return 0;
        if (c == '\\') {
            p->i++;
            int e = peek(p);
            if (e < 0) return 0;
            if (e == '"' || e == '\\' || e == '/' || e == 'b' || e == 'f' || e == 'n' || e == 'r' || e == 't') { p->i++; continue; }
            if (e != 'u' || p->n - p->i < 5) return 0;
            for (int k = 1; k <= 4; k++) if (!hexd(p->b[p->i + k])) return 0;
            p->i += 5;
            continue;
        }
        size_t l = utf8_len(p);
        if (!l) return 0;
        p->i += l;
    }
}

static int number(P *p) {
    if (peek(p) == '-') p->i++;
    if (peek(p) == '0') p->i++;
    else if (peek(p) >= '1' && peek(p) <= '9') while (digit(peek(p))) p->i++;
    else return 0;
    if (peek(p) == '.') {
        p->i++;
        if (!digit(peek(p))) return 0;
        while (digit(peek(p))) p->i++;
    }
    if (peek(p) == 'e' || peek(p) == 'E') {
        p->i++;
        if (peek(p) == '+' || peek(p) == '-') p->i++;
        if (!digit(peek(p))) return 0;
        while (digit(peek(p))) p->i++;
    }
    return 1;
}

static int lit(P *p, const char *w) {
    size_t k = 0;
    while (w[k]) { if (p->i + k >= p->n || p->b[p->i + k] != (uint8_t)w[k]) return 0; k++; }
    p->i += k;
    return 1;
}

static int value(P *p, int depth) {
    int c = peek(p);
    if (c == '{' || c == '[') {
        if (depth + 1 > 64) return 0;
        int close = c == '{' ? '}' : ']';
        p->i++;
        ws(p);
        if (peek(p) == close) { p->i++; return 1; }
        for (;;) {
            if (c == '{') {
                if (peek(p) != '"' || !string(p)) return 0;
                ws(p);
                if (peek(p) != ':') return 0;
                p->i++;
                ws(p);
            }
            if (!value(p, depth + 1)) return 0;
            ws(p);
            if (peek(p) == close) { p->i++; return 1; }
            if (peek(p) != ',') return 0;
            p->i++;
            ws(p);
        }
    }
    if (c == '"') return string(p);
    if (c == '-' || digit(c)) return number(p);
    return lit(p, "true") || lit(p, "false") || lit(p, "null");
}

int json_valid(const uint8_t *s, size_t n) {
    P p = {s, n, 0};
    ws(&p);
    if (!value(&p, 0)) return 0;
    ws(&p);
    return p.i == n;
}
