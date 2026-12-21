# Versioning and compatibility

fastC versions have two parts: **MAJOR.MINOR**. There are no patch releases.

| Change | Version |
|---|---|
| Anything that can break a correct 1.x program, artifact consumer or documented CLI use | Next **major** (2.0) |
| New features, bug fixes, performance work, new targets, new diagnostics | Next **minor** (1.1, 1.2, ...) |

Bug fixes ship in the next minor rather than as point releases. Minors are cut often, so you never have to wait long for a fix, and every release is a complete, tested, signed artifact.

## Tags and artifacts

- Releases are tagged `vMAJOR.MINOR`, e.g. `v1.0`, `v1.1`, `v2.0`.
- Release candidates are tagged `vMAJOR.MINOR-rc.N`, e.g. `v1.0-rc.2`, and are published as pre-releases.
- `fastc --version` prints `fastc MAJOR.MINOR`.
- Every release binary is signed with cosign (keyless) and covered by SLSA provenance. Verification commands are in [docs/supply-chain.md](docs/supply-chain.md).
- Cargo requires three-part versions, so the crates are versioned `MAJOR.MINOR.0`. The trailing `.0` is fixed and never shown.

The first release candidate, `v1.0.0-rc.1`, predates this policy and keeps its three-part tag.

## What "breaking" means

A change is breaking if any of these is true:

- Source that compiles under 1.x fails to compile, or behaves differently, under the new version.
- A documented JSON artifact (`discharge.json`, `caps.json`, diagnostics, `fastc explain` / `context` / `diff` output) removes a field or changes a field's meaning.
- A documented CLI subcommand or flag is removed, or its meaning changes.
- A prelude function's public signature changes.
- A default changes in a way that can fail a previously passing build. For example, making release builds require every contract to be proven.

These are **not** breaking, and can ship in a minor:

- Additive changes: new flags, subcommands, prelude modules, annotations, targets, JSON fields.
- Fixes that make behaviour match the documentation, even if a program relied on the bug. A fix that closes a **soundness** hole (a contract reported as proven that does not hold) always ships in the next minor.
- Better proofs. A newer compiler may prove more obligations, and so remove more runtime checks. It will never remove a check it cannot prove.
- Compiler internals: the AST, IRs, C output formatting, cache layouts, MCP tool descriptions.

The full policy, including the migration-tool commitment for majors, is in [docs/v1.0.md](docs/v1.0.md#breaking-change-policy-after-v10).

## Support

- The latest minor of the current major receives all fixes.
- When a new major ships, the previous major's latest minor receives security and soundness fixes for twelve months.

## Packages

`fastc-core` packages follow the same MAJOR.MINOR scheme and tag format. Before a package reaches 1.0, a minor may break its API; the changelog says so. A package declares the compilers it supports in `fastc.toml`:

```toml
[package]
name = "json"
version = "0.2"
fastc = ">=1.0"
```

## Compiler version requirements

`[package] fastc = "<requirement>"` uses semver requirement syntax. Write it as major.minor (`">=1.0"`, `"~1.2"`); the patch component is always zero.

## Release checklist

Before tagging `vMAJOR.MINOR`:

- `CHANGELOG.md`: the `[Unreleased]` section becomes the release's, with its date and summary. The release workflow uses this `## [MAJOR.MINOR]` section as the GitHub Release notes and fails without it.
- [docs/soundness-record.md](docs/soundness-record.md): a row for every soundness bug fixed in the release (issue, kind, layer, the release that introduced it, the net that found it), the per-release and per-net counts, and the latest fault-injection kill rate (`scripts/fault_injection.py`, #186).
- The nightly soundness workflow passed on the release commit, and a long run of `scripts/soundness.sh` with every compiler (`--compilers gcc,clang,zigcc --opt O0,O2`) found nothing.
- [THREAT_MODEL.md](THREAT_MODEL.md) describes the release: new guarantees, new known holes, and the kill rate it quotes.
