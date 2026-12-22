#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* A log of records in a ring of cap bytes (see the task). Define the
   struct in solution.c. */
typedef struct RingLog RingLog;

/* cap is 3 to 65537; NULL if out of memory. */
RingLog *rl_new(size_t cap);
/* Append rec[0..n): how many old records were dropped, or -1 (rejected). */
int rl_push(RingLog *l, const uint8_t *rec, size_t n);
/* Remove the oldest record into out (room for 65535 bytes): its length, or
   -1 if the log is empty. */
long rl_pop(RingLog *l, uint8_t *out);
size_t rl_count(const RingLog *l);
/* Bytes in use: each record's length plus 2. */
size_t rl_used(const RingLog *l);
void rl_free(RingLog *l);

#endif
