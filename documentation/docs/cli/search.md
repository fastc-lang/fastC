# Search the package index

On fastC main (unreleased), search the [bundled package list](../ecosystem/packages.md)
without a project or a network connection.

```bash
fastc search json
fastc search --caps none --offline
fastc search --caps CapRand --output-format json
fastc search --index file:///absolute/path/packages.toml
```

Search matches a substring of the name or summary, ignoring case. Omit the
query to list everything. Results are sorted by name. JSON returns
`schema`, snapshot `sequence` and a `package` array with the full matching
records. An empty array is a successful search.

`--caps` takes one exact token or `none` for an empty capability list.
For the current single-file libraries, the list covers direct capability
parameters of public functions in `src/lib.fc`. CI compares it with the
add scan across all fastC sources, excluding the aggregate `Caps` token.
Examples can use that bundle to mint individual capabilities.
Extern declarations and unsafe sites (unsafe functions and blocks) in
the library file are counted separately. These checks do not follow
re-exports into the compiler prelude or establish transitive purity.

The snapshot ships with the compiler. There is no background refresh or
online fallback. `--offline` makes the default explicit. Use `--index` only
with a local file you trust. Its author controls the pins and audit claims.
[`fastc add`](add.md) accepts the same option for exact names and fetches
the Git sources separately.
