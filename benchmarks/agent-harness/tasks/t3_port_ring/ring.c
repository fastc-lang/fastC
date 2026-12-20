#include <stdint.h>

/* Forward distance from slot `from` to slot `to` on a ring buffer of
 * `size` slots. */
uint32_t ring_dist(uint32_t from, uint32_t to, uint32_t size) {
    return to >= from ? to - from : size - from + to;
}
