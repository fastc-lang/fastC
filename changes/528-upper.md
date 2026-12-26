`str::to_upper` allocates its output once and preserves the input byte
count. Build-time proofs cover source bounds, arithmetic and the returned
length. The allocator and raw writes remain trusted.
