# Packaging for fastC 2.x

**Status:** draft (decide before 2.0)

## Decision requested

Freeze what a project means when it names, imports, pins and trusts a dependency.
Identify Git sources by URL and package directory. Ship compatibility
modules with the compiler throughout 2.x. A signed catalogue can later help
people choose a commit. A build must still work if the catalogue disappears.

The test case is a reviewer approving an update to JSON. They should be able
to tell which implementation runs, what changed in its contracts and authority,
and whether the build reproduced the reviewed graph. Today a pin on the JSON
package alone cannot answer even the first question.

This proposal follows [Direction](../../../DIRECTION.md) and
[Versioning](../../../VERSIONING.md). It proposes additional **breaking**
validation and lock rules at 2.0. They need explicit approval alongside the
release V3 default, migration tooling and release notes. The rest can ship
incrementally. [#368](https://github.com/fastc-lang/fastC/pull/368) implements
Git subdirectories. Lock v1 and the migration tools below are proposals.

## Inventory at the freeze discussion

* [Project manifests](../../../documentation/docs/cli/project.md) are declarative.
  There is no registry, dependency build script or install hook.
  [The parser](../../../crates/fastc/src/deps/manifest.rs) rejects unknown
  top-level fields. Git and path entries use an untagged representation.
  A workspace builds projects individually.
* [`fastc add`](../../../documentation/docs/cli/add.md) takes a Git URL,
  probes the selected package directory, reports a textual capability scan and native
  libraries, and asks before writing (unless `--yes`). It normally records
  HEAD's commit and the package tree SHA-256 in `fastc.toml` and updates
  `fastc.lock`. Both files record `subdir` when supplied.
  The CLI advertises tags for `--rev`, but [add](../../../crates/fastc/src/main.rs)
  copies an explicit rev and the [fetcher](../../../crates/fastc/src/deps/fetcher.rs)
  treats revisions as object IDs. Use a full commit for interoperability.
  Vendor-first here includes cached Git sources and checked-in path trees.
  There is `fastc fetch` and [`fastc lock`](../../../documentation/docs/cli/lock.md),
  no separate `fastc vendor` command in this checkout.
* The [lock](../../../crates/fastc/src/deps/lockfile.rs) is unversioned TOML
  with name-sorted `[[package]]` records. [Build](../../../crates/fastc/src/build.rs)
  fetches direct manifest entries, records source, version and resolved HEAD,
  leaves dependency edges empty and can write the lock. It enforces either
  available Git hash, rejects disagreement or drift, but warns and proceeds
  when both are absent. A branch selector can still drive fetching.
  `lock --force` can replace a lock hash. Paths are live inputs.
  [Sigstore support](../../../crates/fastc/src/deps/sigstore.rs) is optional
  and missing cosign can skip verification with a warning.
* [SBOM and capability reports](../../../documentation/docs/cli/sbom-caps.md)
  already work offline. CycloneDX and SPDX include compiler, runtime header
  hash, dependency pins, freshly hashed paths and applicable spec lock hash.
  `caps --baseline` flags new package capabilities and individual extern
  declarations, with optional per-function comparison. The unreleased 1.6
  work adds unsafe/extern inventory, `assumptions --baseline` and bundle
  replay. See the [trust boundaries](../../../THREAT_MODEL.md).
* The [prelude](../../../crates/fastc/src/prelude.rs) ships the standard
  library. [#65](https://github.com/fastc-lang/fastC/issues/65) is closed.
  Its comments-only snapshot is historical. The original ten facades
  (`cli`, `log`, `json`, `toml`, `http`, `time`, `base64`, `uuid`,
  `crypto-primitives` over `crypto`, and `regex`) plus
  [CSV](https://github.com/fastc-lang/fastc-core/tree/main/packages/csv) make **eleven facades**.
  They re-export prelude items or wrap capability-taking calls.
  [SQLite](https://github.com/fastc-lang/fastc-core/tree/main/packages/sqlite) brings the total
  to twelve and implements bindings to system libsqlite3.
  Each package has its own `fastc.toml`, `src/lib.fc` and examples.
  SQLite also has a tests directory.
  [JSON](https://github.com/fastc-lang/fastc-core/tree/main/packages/json), CSV and SQLite use
  `0.2.0` manifests. Treat these as previews under the
  [curation plan](../../ecosystem.md). Neither an audit nor a signed package
  release follows from compiler release signing.

## The project contract

### Manifest schema

Publish a normative field/type/default table and parser fixtures with 2.0.
Take the 2.0 schema as implicit for existing files. Reserve top-level
`manifest_version = 2` as its explicit spelling. Reject other versions,
duplicate keys, unknown fields **including inside dependency entries**, and
mixed source kinds. Report the field path and minimum supporting compiler
for recognized future keys. Older readers must fail on semantics they cannot
enforce. A minor may add optional fields whose absence preserves behavior.

| Table | Frozen meaning |
| --- | --- |
| `[package]` | Required string `name`, string `version` (default 0.1, equivalent to 0.1.0), optional string `fastc`, `type` binary (default), library or ffi-wrapper, boolean `strict_modules` default false |
| `[dependencies]` | Local import key to one source table. Git requires `git` and at most one of `rev`, `tag`, `branch`. Optional `subdir`, `sha256` and `sigstore` strings. Local requires only `path`. |
| `[build]` | Ordered string lists `link_libs`, `include_dirs`, empty by default |
| `[workspace]` | Ordered `members` paths, root package still required, separate lock per built project |
| `[verification]`, `[specs]`, `[cache]`, `[lints]` | Preserve existing field types and policy controls, subject to the 2.0 release default. Only the consuming root sets build policy. |

The frozen Git field `subdir` selects a directory relative to the repository
root. Omit it for a package at the root. Reject absolute paths, `..`
components, missing directories, directories without `fastc.toml` and
symlinks that escape the repository. Reject a Git entry containing `path`.
That field selects a local dependency.

`fastc add <url> --path packages/json`, `fastc add <url> --subdir packages/json`
and `fastc add <url>#packages/json` all write `subdir = "packages/json"`.

For example, with illustrative digests and a future JSON release,

```toml
[package]
name = "reader"
version = "1.0"
fastc = ">=2.0, <3.0"

[dependencies]
codec = { git = "https://github.com/fastc-lang/fastc-core", subdir = "packages/json", rev = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" }
```

Keep compiler requirements separate from package constraints. Preserve
`semver::VersionReq` semantics with compiler X.Y evaluated as X.Y.0.
`>=2.3` accepts 2.3, 2.10 and 3.0. Authors who need a ceiling write
`>=2.3, <3.0`. `~2.3` excludes 2.4. Do not insert an implicit major cap
or compare strings. Preserve prerelease matching rules. Omission makes no
compatibility assertion. Reject malformed or unsatisfied requirements for
the root and every selected package before compiling, naming the dependency
chain. Never download a different compiler automatically.

### Versions, identity and selection

Each core package has its own MAJOR.MINOR release line. Fixes increment
MINOR. Use immutable tags of the form `<name>-vX.Y.Z`, such as
`json-v1.0.0` for JSON 1.0. Treat X.Y and X.Y.0 as equivalent.
Reject conflicting releases at the same coordinate. Before 1.0 each minor
can break. From 1.0 a major is required for removing API, strengthening
preconditions, weakening guarantees, widening required authority or lowering
promised verification. Publish compiler floors with every release. Keep
third-party version strings opaque for exact Git pins when they cannot be
normalized. Three-component SemVer for all would add a second release
discipline with no benefit to exact pins.

1. Resolve a source from its exact URL spelling (strip no suffixes or case,
   follow no implicit mirrors) and `subdir`, or a canonical local path relative to
   the declaring manifest. Reject embedded secrets. Package identity is
   source plus declared package name. The local key (`--name` override or
   package name) maps hyphens to underscores for imports. Reject invalid
   module identifiers, collisions after folding and ambiguity with explicit
   local modules. An alias never creates a second copy.
2. During an explicit lock operation resolve a missing selector to HEAD,
   a tag or branch to its commit, and a rev to the full commit ID. Persist
   the commit. Do not consult moving refs again without explicit update.
   Require immutable pins on Git-to-Git edges in published libraries.
   Resolve the reachable manifests in sorted key order. Ignore nested
   project locks as authority. Reject cycles, path escapes from a fetched
   tree and network sources without pins below the root. For v1 disallow
   path edges inside published Git packages. Keep local path development
   available from local projects.
3. Unify identical pins and reject different revisions or trees of one
   identity, even across aliases. Reject the same declared name from two
   sources in one linked program. Print both paths and the conflicting
   pins. For example, if A and B pin different JSON commits, update A or
   B and review the new lock. No last-writer wins or hidden overrides.
   Side-by-side copies would require type, symbol, native ABI and proof
   identities to survive every boundary. Revisit only with explicit design.
4. Reserve optional `version` on Git entries as an assertion on the selected
   release. Add range selection later only to explicit add/update operations
   over an authenticated finite release list. Support exact `=X.Y` and
   compatible `^X.Y` (below next major, exact for 0.Y), intersect constraints,
   filter by compiler and policy, try highest stable numeric pair first,
   backtrack on conflicts in sorted identity order. Exact pins remain hard
   constraints. Fail if no solution. Write exact Git pins. Never let a
   regular build solve ranges, poll tags or silently take a fix.

### Lock v1

Call today's format v0. Introduce independent integer `lock_version = 1`.
Use UTF-8 TOML, LF, deterministic key and array order, no timestamp, cache
path or credentials. Example corresponding to the manifest above,

```toml
lock_version = 1
tree_hash = "fastc-tree-v1"
roots = [{ key = "codec", package = "fastc-core-json" }]

[[package]]
name = "fastc-core-json"
version = "1.0"
source = "git+https://github.com/fastc-lang/fastc-core"
subdir = "packages/json"
resolved = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
dependencies = []
```

Sort packages by unique declared name and edges by local key (UTF-8 bytes).
Each `dependencies` array uses the same edge records as `roots`. Store Git
commit as full lowercase hex (40 digits for SHA-1 repositories) and tree as
64 lowercase hex digits. Copy `subdir` from the manifest when present.
Hash only the selected package directory, with paths relative to it.
A change to SQLite alone leaves the JSON hash unchanged.
For paths use `path+` and project-relative portable
path, omit `resolved`, record snapshot hash. Reject duplicate, dangling,
unreachable or inconsistent records. Compare each manifest selector with
its locked input. For a moving ref or implicit HEAD also store a required
`selector` string (`tag:<name>`, `branch:<name>` or `HEAD`) to detect edits
without network access. Require one selector per identity or an exact rev
matching that selection.

Define `fastc-tree-v1` over regular source files, sorted by relative UTF-8
slash-path bytes. Feed SHA-256 each path, NUL, unsigned 64-bit big-endian
byte length and raw bytes. Exclude directories named `.git`, `target` and
`build` at every depth as in [integrity.rs](../../../crates/fastc/src/deps/integrity.rs).
Excluded bytes must never be inputs. Reject symlinks, submodules, special
files, nonportable separators and case collisions in snapshots. Use Git
blob bytes without checkout filters. Verify the exact snapshot compiled,
including headers. This specifies ordering and containment more tightly
than v0's platform path sort and filesystem traversal. Conversion must
verify v0 first and show any digest change.

* Builds consume a complete lock read-only for Git dependencies. A missing
  or stale pin, manifest/hash disagreement or cache drift fails. A cache
  miss may fetch only the locked commit. Offline misses fail by identity.
  Live paths can change in development with a dirty report. Require matching
  snapshots for release and proposed `--locked` builds. Dependency-free
  projects need no lock. An additive `vendor` command can later export
  validated trees and detached evidence by digest for offline use while
  preserving Git identity.
* `add` and `lock` stage the graph and validate it before replacing files
  with rollback on failure. Preserve existing pins unless explicitly updated.
  `--force` shows the old/new digest and requires intentional acceptance.
  It cannot override manifest pins or required signatures.
* Read v0 throughout 2.x through a compatibility reader for complete,
  verifiable direct pins. Map aliases from the dependency manifests.
  Offer `fastc lock --migrate` with a reviewable diff for ambiguous names,
  missing hashes, newly discovered edges or legacy versions. Never silently
  bless a cache or rewrite files on build. Old clients may ignore new keys,
  so migrate CI readers first and set the project compiler floor to 2.0.
* Reject unknown versions and semantic fields. Allow only ignorable,
  preserved `[metadata]` extensions. Changing digest rules, identity or
  required evidence needs a new lock version, explicit migration and
  continued v1 reading across 2.x. A minor cannot force existing projects
  to upgrade. Keeping the unversioned lock would leave old readers guessing
  whether omitted pins are optional.

## Standard library and existing URLs

Keep `vec`, `str`, `opt`, `res` and `mem` compiler-owned, including intrinsic
representations, ownership rules and runtime primitives. Keep capability
types and the minimal trusted operations that implement them there too.
Extract the eleven facade implementations as ordinary versioned packages.
Other convenience APIs (collections, math and higher-level I/O) can follow
after separating runtime hooks. SQLite remains an external package.
Leaving everything built in couples fixes and audits to compiler releases.
Removing modules immediately breaks standalone source and offline builds.

The twelve packages now live in [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core)
under `packages/<name>/`. Their history was imported. The old
`fastc-core-<name>` repositories carry a "moved" notice. The plan is to
delete them after a fastC release containing #368 ships. Existing pins
can fetch from those URLs only while the repositories exist.

Migrate before deletion. The proposed workflow has two steps.
Use `fastc fix` to preview and apply the change from
each old URL to the monorepo URL and the matching `subdir`. Keep the
package name and any `--name` alias. Run `fastc lock` to pin the corresponding
monorepo commit and hash the package directory. Review the manifest and
lock diff together, including any change to the package bytes.

On fastC 1.5, which lacks `--path`, check out `fastc-core` next to the
project and use a local dependency such as
`codec = { path = "../fastc-core/packages/json" }`.

1. Inventory exports, qualified names, types, effects, contracts, examples
   and trusted runtime dependencies. Freeze fixtures for old pins and
   single files. Test migration against copies of the old repositories.
2. Port one module at a time in its package directory. Start with base64,
   UUID, JSON encoder and CLI per [#27](https://github.com/fastc-lang/fastC/issues/27).
   Require `fastc prove --level V3` in CI for the claimed subset, with a
   compiler floor that actually supports it. Publish a fresh version
   (e.g. 0.3, since 0.2.0 exists). Do not award an entire parser V3 for a
   proved encoder. Test old facade and new implementation independently.
3. Bundle a reviewed snapshot of each extracted module **with the toolchain**
   and re-export it at the old prelude path. Preserve behavior, contracts,
   type identity and public signatures, including `use json::*`. No implicit
   add, network or lock change. Record the bundled revision and digest in
   compiler provenance and SBOM. Old facade bodies resolve their prelude
   references in their own scope, never recursively through a caller alias.
4. Keep implicit prelude lookup stable. An explicit `mod fastc_core_json;`
   binds the dependency, followed by `use fastc_core_json::*;`. A prelude
   name alone never selects an installed package. Reject an explicit module
   binding colliding with a built-in name and offer a fresh alias via
   migration tooling. Keep the bundled compatibility namespace separate
   from the Git graph. Intern identical implementations once. If different
   snapshots of an extracted module would both supply code to a program,
   diagnose the two imports and require alignment. **Gate extraction** on
   preserving all accepted 2.0 combinations. If a mixed use would newly
   fail, keep the original compiler implementation through 2.x and defer
   that switch to a major.
5. Offer an opt-in deprecation lint and `fastc fix` preview that adds a
   reviewed pin and rewrites imports together. Keep the old spellings
   through 2.x, including warning-as-error builds. Removal requires a
   later major. Test the oldest supported compiler against the last
   compatible tag and current fastC against HEAD and historical pins.

## Discovery without a registry

Adopt [#100](https://github.com/fastc-lang/fastC/issues/100) in a dedicated
`fastc-lang/index` Git repository. Serve a static `index/packages.toml`
and detached signature bundle from a pinned HTTPS origin. Host no package
bytes, accept no publish requests from clients and give the index no role
in compiling a lock. A generated docs page can replace hand-maintained
lists. Unreviewed GitHub enumeration would confuse popularity with review.

Illustrative entry for a future audited release, with placeholder evidence,

```toml
schema = 1
sequence = 42
expires = "2027-07-01T00:00:00Z"

[[package]]
name = "json"
package = "fastc-core-json"
version = "1.0"
url = "https://github.com/fastc-lang/fastc-core"
subdir = "packages/json"
rev = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
fastc = ">=2.0"
tier = "core"
status = "active"
summary = "JSON encoder and decoder"
caps = []
externs = []
unsafe_sites = 0
level = "V2"
audit = { date = "2027-01-15", record = "AUDIT.md" }
release_bundle_sha256 = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
```

* Require unique lowercase ASCII names matching `[a-z][a-z0-9-]*`,
  unique normalized name/version pairs, stable owner, URL and `subdir`, and no
  reassignment. Keep revoked coordinates as tombstones. Tiers are core,
  incubator and community. Status is preview, active or revoked. List all
  twelve initially with actual measured data. Allow missing audit and
  signing evidence only for clearly labelled non-installable previews.
  Record unknown measurements explicitly. A facade identifies its prelude
  provider and tested compiler. Empty caps alone cannot establish purity.
* PR only, protected branches, independent maintainer approval plus a
  security reviewer for ownership, native code or trust changes. CI verifies
  schema, reachable full commit, manifest, hash, signatures, compatibility,
  tests and measured capability, unsafe, extern and V-level claims against
  source and transitive inputs. Require a scoped review record for activation.
  For core enforce [#9](https://github.com/fastc-lang/fastC/issues/9) and
  all eight ecosystem criteria, including complete public annotations and
  contracts, capability-typed I/O, signed releases, AGENTS.md, at least 80%
  test coverage on PRs, author plus reviewer and six-monthly AUDIT.md
  (date, reviewers, scope, findings and remediation). Require a private
  reporting route. Expired reviews block new selection.
* Sign exact index bytes with a dedicated Sigstore workflow. Pin issuer,
  workflow identity and trust roots in the client independently of the
  document. Verify signature, transparency evidence, expiry and monotonic
  sequence before atomic cache replacement. Reject rollback and same-sequence
  equivocation against the cached digest. Rotate trust anchors by authenticated
  toolchain update. Revoke by signed snapshot, warn on affected locks during
  review and allow CI to deny them with a pinned advisory snapshot. Never
  silently retarget a build. Offline clients cannot observe newer revocations.
* [#101](https://github.com/fastc-lang/fastC/issues/101) adds `fastc search json`,
  `--caps none`, `--offline` and `--output-format json`. Match name and
  summary, sort by name then descending version, return schema, snapshot
  sequence and matching records. Filter for measured empty capability
  closure only with `--caps none`. Show unsafe and extern exposure separately.
  Offline search can display a verified expired cache marked stale. Adding
  requires a fresh verified snapshot and available verified sources.
* `fastc add json` expands an exact name to the highest eligible active
  release and invokes the URL flow with `subdir` and full rev. Display tier, audit date,
  signer, pins, authority and native changes before confirmation. Verify
  the indexed hash and evidence before writing. Same source, options and
  policy produce identical manifest and lock entries via URL or name.
  Keep discovery receipts outside resolution. Unknown names get suggestions
  and a nonzero exit, never a network search or guessed URL. Preserve
  explicit URL and SSH forms. `--yes` bypasses only the prompt.

## Evidence and policy

A content pin detects changed bytes. It cannot identify the reviewer or
stop someone editing both pins. Protect manifests, locks, policy and
baselines with review against a trusted base. Separate three decisions.

### Who released these bytes?

Require signed tags and detached Sigstore release statements for activated
entries. All core packages share one Sigstore workflow identity in
`fastc-lang/fastc-core`. Signed statements and provenance must name the
package and its `subdir`. Bind URL, version, tag, commit, tree algorithm and
digest, compiler requirement, dependency graph digest, spec and proof
digests and native requirements. Sign exact statement bytes. Keep bundles
outside the hashed tree to avoid self-reference. Check the tag target,
statement contents, bundle digest, certificate issuer, expected repository
and release workflow/ref, signing time and transparency inclusion against
root-approved policy. Reject evidence for a different package or
directory even if the workflow and commit match.

Reserve `[trust]` for root policy and digest-addressed evidence sidecars.
Enforce the same rules for protected URLs regardless of discovery route.
Direct unsigned Git remains possible with explicit reporting outside
required policy. For required signatures a missing verifier, missing offline
evidence or mismatch fails closed. Keep legacy optional `sigstore` semantics
distinct. Making signatures universally mandatory later would break private
and offline projects. Ship stricter profiles as opt-ins.

### What can the package do?

For every graph node report declared and observed verification levels,
capabilities by public function and transitive reach, unsafe functions and
blocks by stable site, extern declarations and calls by ABI and symbol,
native inputs and unresolved analysis. Reserve `[package.assurance]` for
publisher claims (`level`, `caps`, `externs`, `unsafe_sites`). Treat a missing
declaration as unknown. Compare computed results against the declaration
and a separately approved consumer baseline keyed by identity, independent
of version. A new package needs review. Replacing an unsafe site with another
at the same count must show up.

Extend `caps --baseline` and `assumptions --baseline` additively. Fail strict
CI on new grants, changed foreign signatures, new unsafe sites, lowered
levels, weaker specs or missing measurements. Review removals as diffs.
A publisher cannot approve its own increase. V1 keeps runtime checks, V2
combines proof and runtime, V3 requires discharge under the applicable
rules. Apply the root's release V3 default across the graph. Any permitted
opt-out must be explicit in root policy, scoped and visible in reports.
Neither V3 nor an empty capability set certifies C, unsafe code or the
compiler runtime.

### Which specifications and proofs apply?

Ship a per-package bundle containing exported specs and approval evidence,
obligation IDs, generated queries, verdicts, assumptions and a manifest of
hashes. Bind reuse to the exact source tree, public interface and contracts,
approved spec versions, transitive graph and interfaces, compiler and
prelude/runtime hashes, target ABI, verification policy, solver binary,
options and limits. Check spec signatures against consumer-approved keys.
Diff public contracts on update and require review for weakenings.

Regenerate local obligations and match their complete set and query hashes.
Replay imported solver results with `fastc recheck` before seeding a trusted
local cache. Recompute non-solver checks locally. Recheck caller preconditions,
generic instantiations and cross-package assumptions in context. Replay alone
cannot establish that the submitted queries cover the source. On stale or
unusable optional evidence, prove locally under root policy. Reject invalid
required evidence. Never drop a runtime check on the strength of a signed
verdict alone. Solver trust remains as described in the threat model.
Reproving everything is the reference implementation and fallback.

For [#264](https://github.com/fastc-lang/fastC/issues/264), emit deterministic
`provenance.json` alongside `assumptions.json`. Sort by package identity and
qualified function ID. Record package name, `subdir`, source pin,
last modifying commit, declared person/agent, approved spec item and
version, and proof bundle digest.
Use explicit unknowns for unavailable history. Distinguish declared authors
from authenticated signers. Sign the artifact digest in build provenance,
reference it from CycloneDX and SPDX, and let `fastc why <fn>` retrieve the
record. Include transitive edges, bundled modules, native inputs, exceptions
and evidence hashes in SBOM extensions. Keep existing fields stable.

## Native packages

Keep the [SQLite model](https://github.com/fastc-lang/fastc-core/blob/main/packages/sqlite/fastc.toml)
with `[build] link_libs = ["sqlite3"]`. The host supplies the library.
The Git pin covers the wrapper. Show the selected target, ABI, actual
library/header paths and digests when known in native build evidence.
Report unresolved system or runtime-loaded versions explicitly. Strict
reproducibility profiles require a pinned sysroot and verified inputs.

* Preserve root first, then dependencies in key order, declaration order
  within each and first occurrence wins for duplicates. For transitive
  nodes use the lexicographically first full key path. Keep library names
  to nonempty ASCII letters, digits, underscore, dot, plus and hyphen,
  with no leading hyphen. Pass individual compiler arguments.
* Resolve `include_dirs` relative to the declaring manifest. Only the root
  may specify absolute paths. Reject empty or flag-like paths, dependency
  traversal, symlink escapes and excluded inputs. Review header shadowing.
  Reserve `[build] link_dirs` for root-only search directories under the
  same argument validation. Never accept arbitrary dependency flags, shell
  expansion, linker scripts as options, installers or discovery hooks.
  Missing target libraries fail with a diagnostic naming the requesting
  package. Host integration such as Cargo in
  [#339](https://github.com/fastc-lang/fastC/issues/339) can invoke fastC
  externally. A package cannot inject a host build script.
* Reserve contextual `isolated(policy = name)` after `extern "C"` and
  `[isolation]` for [#320](https://github.com/fastc-lang/fastC/issues/320).
  Keep ordinary externs in process and visible as trusted boundaries.
  Future isolated dependencies link into a separate helper only. Bind
  policy, helper digest, codec and resource limits to evidence. Require
  bounded messages, checked untrusted results and explicit isolation errors.
  Unsupported isolation fails with no in-process fallback. Reserve no
  global keyword or new ambient capability for package management.

## Rollout and acceptance

Before tagging 2.0, publish schema fixtures, a migration guide and dry-run
tooling for aliases, unpinned sources, legacy locks and updated defaults.
Check old CLI consumers and both project and standalone imports. Land any
new rejection of previously valid inputs at the major boundary. If a rule
misses that boundary, keep the old behavior for existing projects through
2.x and introduce the rule only behind explicit adoption.

In 2.x, stage extraction, signed catalogue and name commands, offline
export, range helpers, proof interchange, native profiles and isolation
independently. Reserved fields fail as unsupported until implemented.
Require the following before enabling each feature.

| Fixture | Expected result |
| --- | --- |
| v0 lock, moved branch, clean offline cache, then one edited header | Same pinned build before edit, hard failure afterwards, no writes |
| Two aliases for one package at one commit, divergent diamond, cycle, folded alias clash | One node for identical pins, actionable errors for the other graphs |
| Compiler 2.9, 2.10 and 3.0 against bounded and open requirements | Numeric ordering and explicit ceiling only |
| JSON and SQLite at one commit, then a SQLite-only edit | Separate lock entries, unchanged JSON hash, SQLite evidence rejected for JSON |
| Old URL and tag in a local fixture | Migration shows the new URL, `subdir`, commit and package hash |
| Old facade plus bare import, new package, standalone file | Golden exports, contracts, type identity and offline behavior preserved |
| Local signed index fixture, URL/name equivalence, typo, rollback, wrong signer, expired cache | Identical pins on success, no mutation on failure |
| New extern, moved unsafe site, weakened spec, missing query, changed solver | Baseline review or fresh verification, no inherited proof |
| SQLite cross-build, escaping include, invalid flag, unavailable sandbox | Target inputs reported, invalid and unsupported cases fail closed |

## Copy into #326 and #244 before the 2.0 freeze

* Freeze manifest schema, Git `subdir`, strict dependency keys, import alias folding and collision diagnostics. Reserve `manifest_version`, Git `version`, `[trust]` and `[package.assurance]`.
* Freeze lock v1 with commit, `subdir` and SHA-256 of the selected directory only. Freeze graph identity, read-only builds, path snapshot policy and v0 migration. Decide the break from warning on absent pins.
* Freeze compiler requirement semantics (`>=X.Y` has no implicit ceiling), independent MAJOR.MINOR core versions with `<name>-vX.Y.Z` tags, one version per program and explicit updates only.
* Preserve prelude imports and type identity through 2.x. Keep the language kernel built in. Migrate old core URLs to `fastc-lang/fastc-core` and `packages/<name>/` with `fastc fix` and `fastc lock`. Preserve package names.
* Require package name and `subdir` in signed statements and provenance under the shared core Sigstore workflow identity.
* Preserve URL add and reserve bare names for verified index expansion only. Freeze root authority over evidence, verification exceptions and baseline changes.
* Freeze declarative native input ordering and containment. Reserve root `link_dirs`, `[isolation]` and contextual `extern "C" isolated(policy = name)`. No global packaging keyword or build hooks.
* Require migration tooling for every new rejection at 2.0. Leave search, extraction, signed profiles, proof bundles, provenance and isolated helpers additive in 2.x.
