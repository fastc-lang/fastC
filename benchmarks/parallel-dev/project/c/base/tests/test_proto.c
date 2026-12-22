/* Public tests of the proto module. Owned by the maintainers. */
#include <string.h>
#include "minikv.h"
#include "check.h"

int main(void) {
    CHECK(proto_parse_command(S("GET a")) == CMD_GET);
    CHECK(proto_parse_command(S("SET k v")) == CMD_SET);
    CHECK(proto_parse_command(S("AUTH x")) == CMD_AUTH);
    CHECK(proto_parse_command(S("TICK 200")) == CMD_TICK);
    CHECK(proto_parse_command(S("DEL k")) == CMD_DEL);
    CHECK(proto_parse_command(S("INCR k 5")) == CMD_INCR);
    CHECK(proto_parse_command(S("get a")) == E_PARSE);
    CHECK(proto_parse_command(S("GET  a")) == E_PARSE);
    CHECK(proto_parse_command(S("")) == E_PARSE);
    CHECK(proto_parse_command(S("GET a b")) == E_PARSE);
    CHECK(proto_parse_command(S("TICK 12a")) == E_PARSE);
    CHECK(proto_parse_command(S("GET abcdefghijklmnopqrstuvwxyz0123456")) == E_TOOLONG);
    const uint8_t line[] = "SET key val";
    size_t start = 99;
    size_t n = proto_arg(line, sizeof line - 1, 0, &start);
    CHECK(n == 3 && start == 4 && memcmp(line + start, "key", 3) == 0);
    n = proto_arg(line, sizeof line - 1, 1, &start);
    CHECK(n == 3 && start == 8 && memcmp(line + start, "val", 3) == 0);
    CHECK(proto_key_byte('a') && !proto_key_byte(' '));
    CHECK(proto_value_byte('!') && !proto_value_byte(0x7f));
    CHECK_DONE();
}
