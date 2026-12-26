`str::push_bytes` reserves space once and updates the length once per
slice. Its index and arithmetic checks are proven when fastC is built.
