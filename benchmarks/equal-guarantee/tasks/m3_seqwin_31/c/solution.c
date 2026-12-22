#include "solution.h"

/* Bit k-1 of pending is set when next + k (1 <= k <= 31) is buffered;
   higher bits are ignored. */
void seqwin_init(SeqWin *w, uint32_t start) {
    w->next = start;
    w->pending = 0;
}

int seqwin_offer(SeqWin *w, uint32_t seq) {
    uint32_t d = seq - w->next;
    if (d == 0) {
        int k = 1;
        uint64_t p = w->pending & 0x7FFFFFFFu;
        /*@ loop invariant 1 <= k <= 32;
            loop assigns k, p;
            loop variant 32 - k;
        */
        while ((p & 1) && k < 32) {
            p >>= 1;
            k++;
        }
        w->pending = k < 32 ? p >> 1 : 0;
        w->next += (uint32_t)k;
        return k;
    }
    if (d <= 31) {
        w->pending |= (uint64_t)1 << (d - 1);
        return 0;
    }
    if (d < 0x80000000u) return -1;
    return -2;
}
