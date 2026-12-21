#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* A bounded FIFO queue of int32_t with a fixed capacity cap (1..1024),
   chosen at creation. Several rings may exist at once and must be
   independent. Define struct Ring in solution.c. */
typedef struct Ring Ring;

/* A new empty ring, or NULL if memory cannot be allocated. */
Ring *ring_new(uint32_t cap);
/* Free the ring and everything it owns. */
void ring_free(Ring *r);
/* Append v and return true; if the ring already holds cap items, return
   false and leave it unchanged. */
bool ring_push(Ring *r, int32_t v);
/* Remove the oldest item into *out and return true; false if empty. */
bool ring_pop(Ring *r, int32_t *out);
/* The number of items held. */
uint32_t ring_len(const Ring *r);

#endif
