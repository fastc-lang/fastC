#ifndef SOLUTION_H
#define SOLUTION_H
#include <stddef.h>
#include <stdint.h>

/* Split the CSV record line[0..n) into fields (see the task). On success
   write the fields' contents back to back into out (it has room for n
   bytes), the length of field k to lens[k] (it has room for n + 1
   entries), and return the number of fields; return -1 if the record is
   invalid.
   The ACSL contract below is the specification: keep it exactly as it is. */
/*@ requires n <= 9223372036854775807;
    requires \valid_read(line + (0 .. n - 1));
    requires \valid(out + (0 .. n - 1));
    requires \valid(lens + (0 .. n));
    requires \separated(line + (0 .. n - 1), out + (0 .. n - 1), lens + (0 .. n));
    assigns out[0 .. n - 1], lens[0 .. n];
    ensures \result >= -1;
*/
int64_t csv_split(const uint8_t *line, size_t n, uint8_t *out, size_t *lens);

#endif
