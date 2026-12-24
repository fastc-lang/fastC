#include "solution.h"

/* Bit k-1 of pending is set when next + k (1 <= k <= 63) is buffered. */
void seqwin_init(SeqWin *w, uint32_t start) {
    w->next = start;
    w->pending = 0;
}

int seqwin_offer(SeqWin *w, uint32_t seq) {
    uint32_t d = seq - w->next;
    if (d == 0) {
        int k = 1;
        uint64_t p = w->pending;
        /*@ loop invariant 1 <= k <= 64;
            loop assigns k, p;
            loop variant 64 - k;
        */
        while ((p & 1) && k < 64) {
            p >>= 1;
            k++;
        }
        w->pending = k < 64 ? p >> 1 : 0;
        w->next += (uint32_t)k;
        return k;
    }
    if (d <= 63) {
        w->pending |= (uint64_t)1 << (d - 1);
        return 0;
    }
    if (d < 0x80000000u) return -1;
    return -2;
}
