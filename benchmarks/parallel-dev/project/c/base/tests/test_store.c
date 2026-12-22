/* Public tests of the store module. Owned by the maintainers. */
#include <stdio.h>
#include <string.h>
#include "minikv.h"
#include "check.h"

int main(void) {
    kv_store *db = store_new();
    CHECK(db != NULL);
    uint8_t out[64];
    size_t n = 0;
    CHECK(store_set(db, S("k"), S("one")));
    CHECK(store_set(db, S("k"), S("two")));
    CHECK(store_count(db) == 1);
    CHECK(store_get(db, S("k"), out, &n) && n == 3 && memcmp(out, "two", 3) == 0);
    CHECK(store_del(db, S("k")));
    CHECK(!store_del(db, S("k")));
    CHECK(store_count(db) == 0);
    for (int i = 0; i < 64; i++) {
        char key[16];
        int kl = snprintf(key, sizeof key, "key%d", i);
        CHECK(store_set(db, (const uint8_t *)key, (size_t)kl, S("v")));
    }
    CHECK(!store_set(db, S("extra"), S("v")));
    CHECK(store_count(db) == 64);
    store_free(db);
    CHECK(store_key_hash(S("a")) == 3826002220u);
    CHECK(store_key_hash(S("")) == 2166136261u);
    CHECK(store_fnv_step(2166136261u, 'a') == 3826002220u);
    CHECK_DONE();
}
