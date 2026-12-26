The self-hosted frontend now accepts `--spec --pretty` to print `.fcs`
syntax trees as specifications. The differential test checks that Rust
reads back the same tree and that a second pass is stable.
