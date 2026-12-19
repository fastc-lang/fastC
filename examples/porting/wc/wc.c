/*
 * wc.c - count lines, words and bytes, in the style of the classic
 * Unix wc and the K&R "word counting" program (section 1.5.4).
 *
 * Usage: wc [FILE...]
 *   With no FILE, reads standard input. Prints "lines words bytes"
 *   in 7-wide columns, followed by the file name. With more than one
 *   FILE, also prints a "total" line. A file that cannot be opened is
 *   reported on stderr with perror() and makes the exit status 1.
 *
 * A word is a maximal run of bytes that are not space, tab or newline.
 *
 * This is the reference implementation for the fastC port in
 * src/main.fc. SPDX-License-Identifier: MIT
 */
#include <stdio.h>

struct counts {
    long lines;
    long words;
    long bytes;
    int in_word;
};

static void step(struct counts *c, int ch)
{
    c->bytes++;
    if (ch == '\n')
        c->lines++;
    if (ch == ' ' || ch == '\n' || ch == '\t') {
        c->in_word = 0;
    } else if (!c->in_word) {
        c->in_word = 1;
        c->words++;
    }
}

static struct counts count_stream(FILE *f)
{
    struct counts c = {0, 0, 0, 0};
    int ch;
    while ((ch = getc(f)) != EOF)
        step(&c, ch);
    return c;
}

static void report(struct counts c, const char *name)
{
    if (name)
        printf("%7ld %7ld %7ld %s\n", c.lines, c.words, c.bytes, name);
    else
        printf("%7ld %7ld %7ld\n", c.lines, c.words, c.bytes);
}

int main(int argc, char **argv)
{
    struct counts total = {0, 0, 0, 0};
    int status = 0;
    int i;

    if (argc < 2) {
        report(count_stream(stdin), NULL);
        return 0;
    }
    for (i = 1; i < argc; i++) {
        FILE *f = fopen(argv[i], "rb");
        struct counts c;
        if (f == NULL) {
            perror(argv[i]);
            status = 1;
            continue;
        }
        c = count_stream(f);
        fclose(f);
        report(c, argv[i]);
        total.lines += c.lines;
        total.words += c.words;
        total.bytes += c.bytes;
    }
    if (argc > 2)
        report(total, "total");
    return status;
}
