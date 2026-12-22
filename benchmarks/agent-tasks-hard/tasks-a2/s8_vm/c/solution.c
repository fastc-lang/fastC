#include "solution.h"

static int imm_len(uint8_t op) {
    switch (op) {
    case 0x01: case 0x30: case 0x31: case 0x40: case 0x41: return 1;
    case 0x02: return 8;
    case 0x50: return 2;
    case 0x10: case 0x11: case 0x12: case 0x13: case 0x14: case 0x15:
    case 0x20: case 0x21: case 0x22: case 0x23: case 0x51: case 0xFF: return 0;
    default: return -1;
    }
}

static int pops(uint8_t op) {
    switch (op) {
    case 0x10: case 0x11: case 0x12: case 0x13: case 0x14: case 0x21: case 0x23: return 2;
    case 0x15: case 0x20: case 0x22: case 0x31: case 0x41: return 1;
    default: return 0;
    }
}

int vm_run(const uint8_t *prog, size_t n, int64_t *top, int *has_top) {
    int64_t st[256], regs[16] = {0};
    size_t calls[32];
    int sp = 0, cp = 0;
    size_t pc = 0;
    long steps = 0;
    *has_top = 0;
    for (;;) {
        if (pc == n) break;
        if (steps == 100000) return 11;
        steps++;
        uint8_t op = prog[pc];
        int il = imm_len(op);
        if (il < 0) return 5;
        if ((size_t)il > n - pc - 1) return 6;
        const uint8_t *imm = prog + pc + 1;
        size_t next = pc + 1 + (size_t)il;
        if (sp < pops(op)) return 1;
        int64_t a, b;
        switch (op) {
        case 0x01:
            if (sp == 256) return 2;
            st[sp++] = (int8_t)imm[0];
            break;
        case 0x02: {
            uint64_t v = 0;
            for (int k = 7; k >= 0; k--) v = (v << 8) | imm[k];
            if (sp == 256) return 2;
            st[sp++] = (int64_t)v;
            break;
        }
        case 0x10: case 0x11: case 0x12: case 0x13: case 0x14: {
            b = st[--sp];
            a = st[--sp];
            int64_t r;
            if ((op == 0x13 || op == 0x14) && b == 0) return 4;
            if (op == 0x10) { if (__builtin_add_overflow(a, b, &r)) return 3; }
            else if (op == 0x11) { if (__builtin_sub_overflow(a, b, &r)) return 3; }
            else if (op == 0x12) { if (__builtin_mul_overflow(a, b, &r)) return 3; }
            else if (a == INT64_MIN && b == -1) { if (op == 0x13) return 3; r = 0; }
            else r = op == 0x13 ? a / b : a % b;
            st[sp++] = r;
            break;
        }
        case 0x15:
            if (st[sp - 1] == INT64_MIN) return 3;
            st[sp - 1] = -st[sp - 1];
            break;
        case 0x20: if (sp == 256) return 2; st[sp] = st[sp - 1]; sp++; break;
        case 0x21: a = st[sp - 1]; st[sp - 1] = st[sp - 2]; st[sp - 2] = a; break;
        case 0x22: sp--; break;
        case 0x23: if (sp == 256) return 2; st[sp] = st[sp - 2]; sp++; break;
        case 0x30: case 0x31: {
            int take = 1;
            if (op == 0x31) take = st[--sp] == 0;
            if (take) {
                long t = (long)next + (int8_t)imm[0];
                if (t < 0 || (size_t)t > n) return 7;
                next = (size_t)t;
            }
            break;
        }
        case 0x40:
            if (imm[0] >= 16) return 8;
            if (sp == 256) return 2;
            st[sp++] = regs[imm[0]];
            break;
        case 0x41:
            if (imm[0] >= 16) return 8;
            regs[imm[0]] = st[--sp];
            break;
        case 0x50: {
            long t = (long)next + (int16_t)(uint16_t)(imm[0] | (imm[1] << 8));
            if (t < 0 || (size_t)t > n) return 7;
            if (cp == 32) return 9;
            calls[cp++] = next;
            next = (size_t)t;
            break;
        }
        case 0x51:
            if (cp == 0) return 10;
            next = calls[--cp];
            break;
        case 0xFF:
            goto done;
        }
        pc = next;
    }
done:
    if (sp > 0) { *top = st[sp - 1]; *has_top = 1; }
    return 0;
}
