#include "solution.h"

/* A recursive-descent validator over s[0..n). Every parser takes a start
   position i and returns the position after what it read, or -1. */

/* s[i], or -1 at the end. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    assigns \nothing;
    ensures i < n ==> \result == s[i];
    ensures i >= n ==> \result == -1;
*/
static int peek(const uint8_t *s, int64_t n, int64_t i) {
    return i < n ? s[i] : -1;
}

/*@ assigns \nothing;
    ensures \result != 0 <==> '0' <= c <= '9';
*/
static int is_digit(int c) { return c >= '0' && c <= '9'; }

/*@ assigns \nothing; */
static int is_hex(int c) { return is_digit(c) || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F'); }

/* Skip whitespace. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    assigns \nothing;
    ensures i <= \result <= n;
*/
static int64_t ws(const uint8_t *s, int64_t n, int64_t i) {
    /*@ loop invariant \at(i, Pre) <= i <= n;
        loop assigns i;
        loop variant n - i;
    */
    while (i < n && (s[i] == ' ' || s[i] == '\t' || s[i] == '\n' || s[i] == '\r')) i++;
    return i;
}

/* The length of the well-formed UTF-8 sequence at s[i], or 0. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i < n;
    assigns \nothing;
    ensures 0 <= \result <= 4 && i + \result <= n;
*/
static int64_t utf8_len(const uint8_t *s, int64_t n, int64_t i) {
    uint8_t c = s[i];
    int64_t need;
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
    if (n - i <= need) return 0;
    if (s[i + 1] < lo || s[i + 1] > hi) return 0;
    /*@ loop invariant 2 <= k <= need + 1;
        loop assigns k;
        loop variant need + 1 - k;
    */
    for (int64_t k = 2; k <= need; k++)
        if (s[i + k] < 0x80 || s[i + k] > 0xBF) return 0;
    return need + 1;
}

/* A string starting at the '"' at s[i]. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i < n;
    assigns \nothing;
    ensures \result == -1 || i < \result <= n;
*/
static int64_t string(const uint8_t *s, int64_t n, int64_t i) {
    int64_t j = i + 1;
    /*@ loop invariant i < j <= n;
        loop assigns j;
        loop variant n - j;
    */
    for (;;) {
        int c = peek(s, n, j);
        if (c < 0) return -1;
        if (c == '"') return j + 1;
        if (c < 0x20) return -1;
        if (c == '\\') {
            j++;
            int e = peek(s, n, j);
            if (e < 0) return -1;
            if (e == '"' || e == '\\' || e == '/' || e == 'b' || e == 'f' || e == 'n' || e == 'r' || e == 't') {
                j++;
                continue;
            }
            if (e != 'u' || n - j < 5) return -1;
            /*@ loop invariant 1 <= k <= 5;
                loop assigns k;
                loop variant 5 - k;
            */
            for (int k = 1; k <= 4; k++)
                if (!is_hex(s[j + k])) return -1;
            j += 5;
            continue;
        }
        int64_t l = utf8_len(s, n, j);
        if (l == 0) return -1;
        j += l;
    }
}

/* Digits from s[i] on (possibly none). */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    assigns \nothing;
    ensures i <= \result <= n;
    ensures (i < n && '0' <= s[i] <= '9') ==> \result > i;
*/
static int64_t digits(const uint8_t *s, int64_t n, int64_t i) {
    /*@ loop invariant \at(i, Pre) <= i <= n;
        loop assigns i;
        loop variant n - i;
    */
    while (i < n && is_digit(s[i])) i++;
    return i;
}

/* A number starting at s[i]. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    assigns \nothing;
    ensures \result == -1 || i < \result <= n;
*/
static int64_t number(const uint8_t *s, int64_t n, int64_t i) {
    int64_t j = i;
    if (peek(s, n, j) == '-') j++;
    if (peek(s, n, j) == '0') j++;
    else if (peek(s, n, j) >= '1' && peek(s, n, j) <= '9') j = digits(s, n, j);
    else return -1;
    if (peek(s, n, j) == '.') {
        j++;
        if (!is_digit(peek(s, n, j))) return -1;
        j = digits(s, n, j);
    }
    if (peek(s, n, j) == 'e' || peek(s, n, j) == 'E') {
        j++;
        if (peek(s, n, j) == '+' || peek(s, n, j) == '-') j++;
        if (!is_digit(peek(s, n, j))) return -1;
        j = digits(s, n, j);
    }
    return j;
}

/* true, false or null at s[i] (no string literals: they would add a
   memory-model hypothesis to the proof). */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    assigns \nothing;
    ensures \result == -1 || i < \result <= n;
*/
static int64_t word(const uint8_t *s, int64_t n, int64_t i) {
    if (n - i >= 4 && s[i] == 't' && s[i + 1] == 'r' && s[i + 2] == 'u' && s[i + 3] == 'e') return i + 4;
    if (n - i >= 4 && s[i] == 'n' && s[i + 1] == 'u' && s[i + 2] == 'l' && s[i + 3] == 'l') return i + 4;
    if (n - i >= 5 && s[i] == 'f' && s[i + 1] == 'a' && s[i + 2] == 'l' && s[i + 3] == 's' && s[i + 4] == 'e')
        return i + 5;
    return -1;
}

/* One value at s[i], nested `depth` containers deep. */
/*@ requires 0 <= n && \valid_read(s + (0 .. n - 1));
    requires 0 <= i <= n;
    requires 0 <= depth <= 64;
    decreases 64 - depth;
    assigns \nothing;
    ensures \result == -1 || i < \result <= n;
*/
static int64_t value(const uint8_t *s, int64_t n, int64_t i, int depth) {
    int c = peek(s, n, i);
    if (c == '{' || c == '[') {
        if (depth + 1 > 64) return -1;
        int close = c == '{' ? '}' : ']';
        int64_t j = ws(s, n, i + 1);
        if (peek(s, n, j) == close) return j + 1;
        /*@ loop invariant i < j <= n;
            loop assigns j;
            loop variant n - j;
        */
        for (;;) {
            if (c == '{') {
                if (peek(s, n, j) != '"') return -1;
                j = string(s, n, j);
                if (j < 0) return -1;
                j = ws(s, n, j);
                if (peek(s, n, j) != ':') return -1;
                j = ws(s, n, j + 1);
            }
            int64_t v = value(s, n, j, depth + 1);
            if (v < 0) return -1;
            j = ws(s, n, v);
            if (peek(s, n, j) == close) return j + 1;
            if (peek(s, n, j) != ',') return -1;
            j = ws(s, n, j + 1);
        }
    }
    if (c == '"') return string(s, n, i);
    if (c == '-' || is_digit(c)) return number(s, n, i);
    return word(s, n, i);
}

int json_valid(const uint8_t *s, size_t n) {
    int64_t m = (int64_t)n;
    int64_t i = ws(s, m, 0);
    int64_t v = value(s, m, i, 0);
    if (v < 0) return 0;
    return ws(s, m, v) == m;
}
