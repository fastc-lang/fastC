#include "solution.h"

/* Bit k-1 of pending is set when next + k (1 <= k <= 63) is buffered. */
void seqwin_init(SeqWin *w, uint32_t start) {
    w->next = start;
    w->pending = 0;
}

int seqwin_offer(SeqWin *w, uint32_t seq) {
    if (seq < w->next) return -2;
    uint32_t d = seq - w->next;
    if (d == 0) {
        int k = 1;
        w->next += 1;
        while (w->pending & 1) {
            w->pending >>= 1;
            w->next += 1;
            k++;
        }
        w->pending >>= 1;
        return k;
    }
    if (d <= 63) {
        w->pending |= (uint64_t)1 << (d - 1);
        return 0;
    }
    if (d < 0x80000000u) return -1;
    return -2;
}
