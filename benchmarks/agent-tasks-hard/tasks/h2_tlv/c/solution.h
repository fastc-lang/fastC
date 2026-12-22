#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Count the leaf records of the TLV message buf[0..len) (see the task), or
   return -1 if the message is malformed. */
int64_t tlv_count(const uint8_t *buf, size_t len);

#endif
