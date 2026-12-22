#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Replace the contents of the file at path with data[0..len) (see the
   task). Return 0 on success, -1 on failure. */
int replace_file(const char *path, const uint8_t *data, size_t len);

#endif
