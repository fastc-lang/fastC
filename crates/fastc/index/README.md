# Reviewing packages.toml

Propose changes by pull request. The compiler crate includes this file so
installed binaries and source distributions carry the same snapshot.
Increment `sequence` for each revision. Schema 1 has one record per exact
lowercase name. A record pins the Git URL, optional relative `subdir`,
40-digit commit and 64-digit subtree SHA-256 in lowercase hex. Record the
manifest package name, version and fastC requirement (`*` when omitted),
summary, tier, status, sorted unique capabilities and library extern and
unsafe counts. Omit `audit` until there is a dated record. See
[search](../../../documentation/docs/cli/search.md) for measurement scope.

Both `preview` and `active` are installable. Use `inactive` to retain a
searchable entry while disabling name expansion. Tier follows the
[ecosystem plan](../../../docs/ecosystem.md).

- **core** identifies fastc-core maintainers. The initial unaudited packages
  are previews. Promotion requires full annotations, capability-typed I/O,
  public contracts, signed releases, agent guidance, 80% test coverage,
  independent review and six-month audits.
- **incubator** is for candidates still gathering evidence, including
  those with fewer than three production users. Core candidates may have
  at most five transitive dependencies outside core.
- **community** is reserved for external maintainers after the first audit
  cycle and 12 months. Capability and contract metadata remain required.
  Signatures and audits are optional.

Run `python3 scripts/package_index.py` to regenerate the documentation.
After rebuilding, `python3 scripts/package_index.py --check --verify target/debug/fastc`
checks the page and exercises add against the pinned sources in a fresh
cache. This CI step needs network access. It declines each prompt.
