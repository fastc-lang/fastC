### Fixed

- After a helper started writing to a slice, incremental `fastc prove`
  could still report that a caller preserved the slice's contents.
  Module records now retain local writes and call edges so the verifier
  can recompute indirect effects and invalidate affected proofs. Rerun
  affected proofs with the updated compiler (#231, #329).
