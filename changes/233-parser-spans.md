### Fixed
- Check token spans, numeric prefixes, test domains and header delimiters before arithmetic in the self-hosted parser. Use the parsed token index for named imports (#233).
- Keep the full nonnegative `i128` literal range in syntax dumps and pretty-printing, and enforce the narrower `u64` range on `@stack` (#233).
