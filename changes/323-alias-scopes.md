### Fixed
- Resolve colliding type names by module before expanding refinements. A tokenizer can declare `struct CodePoint` alongside the Unicode prelude, and importing `unicode::CodePoint` still enforces its scalar range (#323).
