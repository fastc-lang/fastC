/* guard: the session's authentication, lockout and token bucket (SPEC.md,
 * "Sessions, authentication and the rate limiter"). The interface is in
 * include/minikv.h. */
#include "minikv.h"

uint32_t guard_refill_tokens(uint32_t tokens, uint32_t carry, uint32_t ms) {
    (void)carry; (void)ms; /* TODO(guard) */
    return tokens;
}

uint32_t guard_refill_carry(uint32_t tokens, uint32_t carry, uint32_t ms) {
    (void)tokens; (void)ms; /* TODO(guard) */
    return carry;
}

uint32_t guard_next_failures(uint32_t failures, bool matched) {
    (void)matched; /* TODO(guard) */
    return failures;
}

void guard_init(guard *g) {
    (void)g; /* TODO(guard) */
}

bool guard_locked(const guard *g) {
    (void)g; /* TODO(guard) */
    return false;
}

bool guard_authed(const guard *g) {
    (void)g; /* TODO(guard) */
    return false;
}

void guard_tick(guard *g, uint32_t ms) {
    (void)g; (void)ms; /* TODO(guard) */
}

bool guard_take(guard *g) {
    (void)g; /* TODO(guard) */
    return false;
}

bool guard_ct_eq(const uint8_t *a, size_t alen, const uint8_t *b, size_t blen) {
    (void)a; (void)alen; (void)b; (void)blen; /* TODO(guard) */
    return false;
}

bool guard_auth(guard *g, const uint8_t *token, size_t tlen, const uint8_t *secret, size_t slen) {
    (void)g; (void)token; (void)tlen; (void)secret; (void)slen; /* TODO(guard) */
    return false;
}
