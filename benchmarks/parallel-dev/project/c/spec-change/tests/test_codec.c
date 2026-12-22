/* Public tests of the codec module. Owned by the maintainers. */
#include "minikv.h"
#include "check.h"

int main(void) {
    CHECK(codec_parse_u32(S("0")) == 0);
    CHECK(codec_parse_u32(S("4294967295")) == 4294967295LL);
    CHECK(codec_parse_u32(S("17")) == 17);
    CHECK(codec_parse_u32(S("4294967296")) == -1);
    CHECK(codec_parse_u32(S("007")) == -1);
    CHECK(codec_parse_u32(S("")) == -1);
    CHECK(codec_parse_u32(S("1x")) == -1);
    CHECK(codec_apply_delta(1, 2) == 3);
    CHECK(codec_apply_delta(4294967295u, 1) == -1);
    CHECK(codec_apply_delta(5, -6) == -1);
    CHECK(codec_apply_delta(5, -5) == 0);
    CHECK(codec_digit_step(429496729, 5) == 4294967295LL);
    CHECK(codec_digit_step(429496729, 6) == -1);
    CHECK_DONE();
}
