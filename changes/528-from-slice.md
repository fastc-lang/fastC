`vec::from_slice` fills a fresh buffer in one pass. V3 replay checks
the source index and returned length for byte and struct slices.
