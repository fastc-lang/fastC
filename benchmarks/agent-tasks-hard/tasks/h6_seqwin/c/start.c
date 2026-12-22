#include "solution.h"

void seqwin_init(SeqWin *w, uint32_t start) {
    w->next = start;
    w->pending = 0;
}

int seqwin_offer(SeqWin *w, uint32_t seq) {
    (void)w;
    (void)seq;
    return -2;
}
