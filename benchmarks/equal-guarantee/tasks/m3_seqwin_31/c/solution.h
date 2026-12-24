#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* The receiver's state; you may use the two fields as you like. */
typedef struct {
    uint32_t next;
    uint64_t pending;
} SeqWin;

/* A receiver that expects `start` first (see the task).
   The ACSL contracts below are the specification: keep them exactly as
   they are. */
/*@ requires \valid(w);
    assigns *w;
*/
void seqwin_init(SeqWin *w, uint32_t start);

/*@ requires \valid(w);
    assigns *w;
    ensures -2 <= \result <= 32;
*/
int seqwin_offer(SeqWin *w, uint32_t seq);

#endif
