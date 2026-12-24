#include "solution.h"

int64_t decode_varints(const uint8_t *buf, size_t len, uint64_t *out) {
    size_t pos = 0;
    int64_t count = 0;
    /*@ loop invariant 0 <= pos <= len;
        loop invariant 0 <= count <= pos;
        loop assigns pos, count, out[0 .. len - 1];
        loop variant len - pos;
    */
    while (pos < len) {
        uint64_t value = 0;
        size_t i = 0;
        /*@ loop invariant 0 <= i <= 9;
            loop invariant pos + i < len;
            loop assigns i, value;
            loop variant 9 - i;
        */
        for (;;) {
            uint8_t b = buf[pos + i];
            if (i == 9 && b > 1) return -1;
            value |= (uint64_t)(b & 0x7F) << (7 * i);
            if ((b & 0x80) == 0) {
                if (b == 0 && i > 0) return -1;
                break;
            }
            if (i == 9) return -1;
            if (i + 1 >= len - pos) return -1;
            i++;
        }
        out[count] = value;
        count++;
        pos += i + 1;
    }
    return count;
}
