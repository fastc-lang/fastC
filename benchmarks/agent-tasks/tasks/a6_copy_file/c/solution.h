#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* Copy every byte of the file at path src to path dst (create dst, or
   truncate it if it exists). Files may be binary (any byte values) and up
   to 16 MiB. Returns the number of bytes copied, or -1 if src cannot be
   read (missing, a directory, ...) or dst cannot be written. Don't run
   external programs. Release every resource you acquire. */
int64_t copy_file(const char *src, const char *dst);

#endif
