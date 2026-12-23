# SBOM and capability report

!!! note "Since 1.4"
    `fastc sbom` and `fastc caps` are on `main` and ship in 1.4.

Security teams ask two questions about a build: what went into it, and
what can it do. `fastc sbom` answers the first, `fastc caps` the second.
Both read only what the project already pins, need no network, and give
the same output for the same inputs, so they work as CI artefacts and as
committed baselines.

## `fastc sbom`

```bash
fastc sbom [--format cyclonedx|spdx] [-o FILE] [--require-pinned]
```

Writes a software bill of materials for the project in the current
directory:

- one component per dependency in `fastc.toml`. Git dependencies carry
  their URL, the commit resolved in `fastc.lock` and the content SHA-256
  that `fastc lock` recorded. Path (vendored) dependencies are hashed the
  same way when the SBOM is generated;
- the compiler version (as the tool that produced the build);
- `fastc_runtime.h`, the C runtime header the compiler embeds in every
  build, with its SHA-256;
- when the project has approved specifications, the SHA-256 of
  `specs.lock` (line endings normalized), as the CycloneDX metadata
  property `fastc:specs-lock-sha256` and in the SPDX root package's
  comment. It pins which version of the specs the build was checked
  against;
- since 1.6 (unreleased, #183), for the project and every dependency
  whose source is present, how many `extern` functions it declares and
  how many `unsafe` blocks and `unsafe fn`s it has, counted from the
  source: CycloneDX properties `fastc:assumptions:extern_functions`,
  `fastc:assumptions:unsafe_blocks` and `fastc:assumptions:unsafe_fns`
  (on the component, and in the metadata for the project), and a
  sentence in each SPDX package's comment. The full ledger, which needs
  the proofs, is [`fastc assumptions`](assumptions.md);
- since 1.6 (unreleased, [RFC 0026](../language/embedded-data.md)), every
  data file the program embeds (`[embed]` in `fastc.toml`): a CycloneDX
  component of type `data` named by its path, with its SHA-256 and the
  properties `fastc:embed` (its key), `fastc:size` and `fastc:locked`
  (whether `fastc.lock` records that hash), and in SPDX a `FILE` package
  with a `SHA256` checksum that the root package `CONTAINS`.

| Option | Description |
|--------|-------------|
| `--format cyclonedx` | CycloneDX 1.5 JSON (default) |
| `--format spdx` | SPDX 2.3 JSON |
| `-o, --output FILE` | Write to `FILE` instead of stdout |
| `--require-pinned` | Fail when a git dependency has no recorded sha256 (run `fastc lock`) |

The SHA-256 of a dependency is fastC's content-tree hash: every file of
the fetched tree except `.git/`, as `fastc lock` records and every build
verifies. The timestamp comes from `SOURCE_DATE_EPOCH` when it is set,
otherwise the current time. Both formats are validated against their
official JSON schemas in fastC's test suite.

A CycloneDX component for a git dependency looks like this:

```json
{
  "type": "library",
  "bom-ref": "pkg:generic/json@0.2.0?vcs_url=git+https://github.com/acme/fastc-json@0123456789abcdef0123456789abcdef01234567",
  "name": "json",
  "version": "0.2.0",
  "purl": "pkg:generic/json@0.2.0?vcs_url=git+https://github.com/acme/fastc-json@0123456789abcdef0123456789abcdef01234567",
  "hashes": [{"alg": "SHA-256", "content": "4f2a9c0d…"}],
  "externalReferences": [{"type": "vcs", "url": "https://github.com/acme/fastc-json"}],
  "properties": [
    {"name": "fastc:source", "value": "git"},
    {"name": "fastc:pinned", "value": "true"},
    {"name": "fastc:commit", "value": "0123456789abcdef0123456789abcdef01234567"}
  ]
}
```

## `fastc caps`

```bash
fastc caps [FILE] [--output-format json|markdown] [-o FILE]
           [--baseline FILE [--per-function]]
```

Lists, for the project and each dependency, the functions that take a
capability parameter (`ref(CapNetConnect)` and so on, including impl
methods and module functions) and the `extern` (FFI) functions it
declares. FFI code runs outside the capability system, so it is reported
as the pseudo-capability `FFI`. Dependencies must be fetched
(`fastc fetch` or a build) first. With `FILE`, it reports that one file.

```text
$ fastc caps --output-format markdown
# Capability report

- package app (root): CapTimeRead (1 fn)
- package http: CapNetConnect (3 fns)
- package json: none
...
```

The JSON report (`"schema": "fastc.caps.report.v1"`) lists packages root
first, then by name, and functions by name. It has no paths or
timestamps, so it diffs cleanly:

```json
{
  "packages": [
    {
      "capabilities": {"CapNetConnect": 1},
      "ffi": [],
      "functions": [
        {"caps": ["CapNetConnect"], "name": "get", "public": true}
      ],
      "name": "http",
      "root": false
    }
  ],
  "schema": "fastc.caps.report.v1"
}
```

Since 1.6 (unreleased, [RFC 0025](../language/untrusted.md)) a package
that handles untrusted data also lists its untrusted surface, so a
reviewer sees it at once: every `@validator` (`validators`, as
signatures), every place untrusted data enters (`untrusted_inputs`: a
parameter of untrusted type, a call to a prelude `*_untrusted` reader or
to an extern function declared to return untrusted data) and every
function that uses the escape hatch `peer::assume_valid`
(`assumed_valid`, with the number of calls). A package without untrusted
data has none of these keys, so its report is unchanged.

```json
{
  "assumed_valid": [{"calls": 1, "function": "trusting"}],
  "untrusted_inputs": [
    {"function": "on_message", "source": "param msg: untrusted(Str)"},
    {"function": "serve", "source": "calls net::recv_untrusted"}
  ],
  "validators": ["parse_tab_id(untrusted(ref(Str))) -> res(u32, DecodeError)"]
}
```

### Baseline check

Commit a baseline, then compare every change against it:

```bash
fastc caps -o caps.baseline.json          # write (or refresh) the baseline
fastc caps --baseline caps.baseline.json  # exit 1 on a new grant
```

A new grant is a capability (or `FFI`) that a package uses and the
baseline does not record for it, for example a dependency update that
adds a `ref(CapNetConnect)` parameter:

```text
New capability grants versus caps.baseline.json:
  package net: +CapNetConnect
Review them; if intended, update the baseline with `fastc caps -o caps.baseline.json`.
```

`--fail-on-new-caps FILE` is an alias for `--baseline FILE`. Since 1.4,
every `extern` function a package declares that the baseline
does not list fails the check (`package net: fn remove +FFI`), even when
the package already declared other extern functions: each foreign function
is its own grant of authority. With
`--per-function`, a capability that reaches a function that did not take
it before also fails, even when its package already used it. Since 1.6
(unreleased), a function that starts using `peer::assume_valid` fails it
too (`package ipc: fn trusting +assume_valid`). Capabilities
that disappear are printed as notes and never fail.

Accepting a new grant is a reviewed change to `caps.baseline.json`, so
the capability widening shows up in the pull request diff. Contract
changes have their own gate: `fastc spec check` fails on a spec change
that `specs.lock` has not approved (see [Spec](spec.md)).

## CI recipe

```yaml
# .github/workflows/supply-chain.yml
name: Supply chain
on: [pull_request]
permissions:
  contents: read
jobs:
  sbom-and-caps:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@<sha> # v4
      # Install a pinned, signature-checked fastc (see Installation, "In CI").
      - name: Fetch dependencies
        run: fastc fetch
      - name: SBOM
        run: |
          fastc sbom --require-pinned -o sbom.cdx.json
          fastc sbom --format spdx -o sbom.spdx.json
      - name: Spec approval gate (projects with specs/)
        run: fastc spec check
      - name: Capability baseline
        run: |
          fastc caps --output-format markdown >> "$GITHUB_STEP_SUMMARY"
          fastc caps --baseline caps.baseline.json
      # Since 1.6 (unreleased): fail on a new extern call, unsafe block,
      # runtime-only obligation or lower-level dependency (#183). Needs
      # the same Z3 the baseline was written with.
      - name: Assumptions baseline
        run: |
          pip install z3-solver==4.13.0.0
          fastc assumptions --baseline assumptions.baseline.json
      - uses: actions/upload-artifact@<sha> # v4
        with:
          name: sbom
          path: sbom.*.json
```

Pin actions by commit SHA, as fastC's own workflows do. The
assumptions baseline is described in [`fastc assumptions`](assumptions.md#baseline-check);
publishing and rechecking proof bundles in [Proof bundles and recheck](recheck.md#ci-recipe-publish-the-bundle-recheck-in-a-separate-job). The
[capability audit walkthrough](../language/capability-audit.md) shows the
report on a worked example.
