/* guard: the session's authentication, lockout and token bucket (SPEC.md,
 * "Sessions, authentication and the rate limiter"). The interface is in
 * include/minikv.h. */
#include "minikv.h"

uint32_t guard_refill_tokens(uint32_t tokens, uint32_t carry, uint32_t ms) {
    uint64_t t = (uint64_t)tokens + ((uint64_t)carry + ms) / 200;
    return t >= 10 ? 10 : (uint32_t)t;
}

uint32_t guard_refill_carry(uint32_t tokens, uint32_t carry, uint32_t ms) {
    uint64_t total = (uint64_t)carry + ms;
    if ((uint64_t)tokens + total / 200 >= 10) return 0;
    return (uint32_t)(total % 200);
}

uint32_t guard_next_failures(uint32_t failures, bool matched) { return matched ? 0 : failures + 1; }

void guard_init(guard *g) {
    g->authed = false;
    g->locked = false;
    g->failures = 0;
    g->tokens = 10;
    g->carry = 0;
}

bool guard_locked(const guard *g) { return g->locked; }

bool guard_authed(const guard *g) { return g->authed; }

void guard_tick(guard *g, uint32_t ms) {
    uint32_t t = g->tokens, c = g->carry;
    g->tokens = guard_refill_tokens(t, c, ms);
    g->carry = guard_refill_carry(t, c, ms);
}

bool guard_take(guard *g) {
    if (g->tokens == 0) return false;
    g->tokens--;
    return true;
}

bool guard_ct_eq(const uint8_t *a, size_t alen, const uint8_t *b, size_t blen) {
    if (alen != blen) return false;
    uint8_t diff = 0;
    for (size_t i = 0; i < alen; i++) diff |= (uint8_t)(a[i] ^ b[i]);
    return diff == 0;
}

bool guard_auth(guard *g, const uint8_t *token, size_t tlen, const uint8_t *secret, size_t slen) {
    bool matched = guard_ct_eq(token, tlen, secret, slen);
    g->failures = guard_next_failures(g->failures < 3 ? g->failures : 2, matched);
    g->authed = matched;
    if (g->failures >= 3) g->locked = true;
    return matched;
}
