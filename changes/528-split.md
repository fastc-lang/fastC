`str::split` copies each nonempty field into one allocation. Build-time
proofs cover delimiter reads and segment bounds. Empty fields, including
the final field after a trailing delimiter, are preserved.
