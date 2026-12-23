#ifndef SOLUTION_H
#define SOLUTION_H
#include <stdint.h>

/* The receiver's state; you may use the two fields as you like. */
typedef struct {
    uint32_t next;
    uint64_t pending;
} SeqWin;

void seqwin_init(SeqWin *w, uint32_t start);
int seqwin_offer(SeqWin *w, uint32_t seq);

#endif
