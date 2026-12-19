/* bug.c - the same parser step in plain C, as an agent would write it.
 *
 *   cc -std=c11 -Wall -Wextra -o bug bug.c && ./bug <buf_len> <offset> <len>
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Return where the payload ends, or `offset` (an empty payload) if the
 * frame runs past the buffer. */
static uint32_t payload_end(uint32_t buf_len, uint32_t offset, uint32_t len) {
    uint32_t end = offset + len;
    if (end > buf_len) {
        return offset;
    }
    return end;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "usage: %s <buf_len> <offset> <len>\n", argv[0]);
        return 2;
    }
    uint32_t buf_len = (uint32_t)strtoul(argv[1], NULL, 10);
    uint32_t offset = (uint32_t)strtoul(argv[2], NULL, 10);
    uint32_t len = (uint32_t)strtoul(argv[3], NULL, 10);

    uint8_t *buf = calloc(buf_len, 1);       /* the received packet */
    static uint8_t payload[65536];
    if (buf == NULL || offset > buf_len) {
        return 2;
    }

    uint32_t end = payload_end(buf_len, offset, len);
    uint32_t n = end - offset;               /* payload length */
    printf("payload_end(%u, %u, %u) = %u, copying %u bytes\n",
           buf_len, offset, len, end, n);
    fflush(stdout);
    memcpy(payload, buf + offset, n);
    printf("copied\n");
    free(buf);
    return 0;
}
