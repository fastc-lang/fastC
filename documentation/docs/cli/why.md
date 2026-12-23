# fastc why

*Unreleased, [#264](https://github.com/fastc-lang/fastC/issues/264).* Trace a function in a project build to the change, spec and proof evidence recorded for that build.

```bash
# In examples/specs/frame
fastc build --bundle proof
fastc why frame_wide::payload_end
fastc sbom -o bom.json
```

`fastc why` checks the whole hash chain in `build/provenance.json` and prints the matching JSON record. Use the exact qualified name, including the type for methods. A missing file, invalid chain or unknown function fails the command. For a custom build directory or an archived build, use `fastc why main --from out/provenance.json`. The query reads the artifact without consulting current sources.

## Record a change

The factory supplies an optional `fastc-changes.json` beside `fastc.toml`. Each key names a function and each value identifies the last merged change to that function. For example, a factory can maintain this entry for a function called `main`.

```json
{
  "main": {
    "author": "agent-17",
    "commit": "0123456789abcdef0123456789abcdef01234567",
    "definition_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
  }
}
```

Start with a build without the work order. Take `definition_sha256` from each record, match changed functions to reviewed work orders, and retain earlier entries for unchanged functions. Rebuild with the resulting file. The digest covers the compiler-formatted declaration and body after spec binding, excluding doc comments. Formatting or compiler changes can affect this representation. Use the proof manifest for hashes of the actual source files.

A stale digest, unknown function, blank author or invalid commit ID (expected 40 or 64 hex digits) fails the build, including on a cache hit. Missing entries yield null author and commit. The factory is responsible for checking identities and last-touch commits against its merge history. fastC makes no Git calls and does not authenticate these declarations.

## Read the evidence

Every project build writes `fastc.provenance.v1` beside [assumptions.json](assumptions.md). The sorted `functions` array covers loaded source functions including methods and dependency modules. Tests, extern declarations, the prelude and compiler-generated functions are excluded. Generic definitions appear once.

- `spec` names the [@implements binding](../language/spec-files.md). `spec_version` and `approved_version` are the current and locked item hashes from the [spec gate](spec.md). They can differ under a warning policy. Missing bindings or approvals yield null.
- `bundle_sha256` hashes the exact [proof bundle](recheck.md) manifest for this build. Every function shares that digest. Without `--bundle` it is null. Check the report for actual verdicts and runtime checks.
- `previous_sha256` starts with SHA-256 of the UTF-8 schema name. Each next link hashes the previous record as compact JSON in emitted field order. `head_sha256` holds the final digest. Keep the original pretty-printed bytes including the final newline. Readers enforce this encoding.

[fastc sbom](sbom-caps.md) includes the checked head as `fastc:provenance-sha256` in CycloneDX metadata or the SPDX root package comment when the default build artifact exists. It describes that last build. Rebuild before generating a release SBOM. Someone who can replace both files can recompute the chain. Sign or independently archive the SBOM and compare its pinned head before trusting a downloaded ledger.

## CI recipe

Run in a clean package checkout with Z3, jq and the reviewed work order installed. This policy requires attribution for every function and a matching approval for each explicit binding.

```bash
set -eu
fastc build --release --bundle proof
fastc recheck proof
fastc sbom -o bom.json
digest=$(sha256sum proof/manifest.json | cut -d' ' -f1)
jq -e --arg digest "$digest" '
  (.functions | length > 0) and
  all(.functions[];
    .author != null and .commit != null and .bundle_sha256 == $digest and
    (.spec == null or (.spec_version != null and .spec_version == .approved_version)))
' build/provenance.json
```

Publish the ledger, assumptions and proof directory alongside the signed SBOM. Run this per package when bundling workspace members.
