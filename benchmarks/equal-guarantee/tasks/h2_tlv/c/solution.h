#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Count the leaf records of the TLV message buf[0..len) (see the task), or
   return -1 if the message is malformed.
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires len <= 9223372036854775807;
    requires \valid_read(buf + (0 .. len - 1));
    assigns \nothing;
    ensures \result >= -1;
*/
int64_t tlv_count(const uint8_t *buf, size_t len);

#endif
