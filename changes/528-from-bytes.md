`str::from_bytes` copies the input directly into its backing vector,
avoiding a separate pass that initialized the buffer with zeros.
