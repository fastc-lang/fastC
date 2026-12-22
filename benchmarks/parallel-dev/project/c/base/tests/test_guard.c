/* Public tests of the guard module. Owned by the maintainers. */
#include "minikv.h"
#include "check.h"

int main(void) {
    guard g;
    guard_init(&g);
    for (int i = 0; i < 10; i++) CHECK(guard_take(&g));
    CHECK(!guard_take(&g));
    guard_tick(&g, 199);
    CHECK(!guard_take(&g));
    guard_tick(&g, 1);
    CHECK(guard_take(&g));

    guard h;
    guard_init(&h);
    CHECK(guard_auth(&h, S("opensesame"), S("opensesame")));
    CHECK(guard_authed(&h));
    CHECK(!guard_auth(&h, S("nope"), S("opensesame")));
    CHECK(!guard_auth(&h, S("nope"), S("opensesame")));
    CHECK(!guard_locked(&h));
    CHECK(!guard_auth(&h, S("nope"), S("opensesame")));
    CHECK(guard_locked(&h));

    CHECK(guard_ct_eq(S("abc"), S("abc")));
    CHECK(!guard_ct_eq(S("abc"), S("abd")));
    CHECK(!guard_ct_eq(S("abc"), S("ab")));
    CHECK(guard_refill_tokens(0, 199, 1) == 1);
    CHECK(guard_refill_carry(0, 150, 100) == 50);
    CHECK_DONE();
}
