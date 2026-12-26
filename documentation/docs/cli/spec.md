# fastc spec

*Since 1.4.* Check spec files (`specs/*.fcs`) against their implementations and against `specs.lock`, list them, and approve spec changes. The language side is in [Spec files](../language/spec-files.md).

```
fastc spec check [--json] [--level LEVEL] [--no-smt] [--since GIT_REF] [--prove-rlimit N] [--prove-timeout-ms MS]
fastc spec list [--json]
fastc spec approve [--item NAME]... [--yes] [--key PATH] [--as IDENTITY]
```

All three work on the project around the current directory (the nearest `fastc.toml`).

## fastc spec check

Put proposed `.fcs` files under `spec-drafts/` at the project root.
`fastc spec check` lists these separately and checks their syntax. Its
JSON report adds `drafts` when present, with `path`, `functions` and
`error` for each file. A draft syntax error does not fail the active
check. Drafts have no effect on builds, `@implements` or `specs.lock`.
To submit a draft for approval, move it into `specs/`, implement it and
run the usual checks. Moving an approved file out of `specs/` still
counts as a removal.

Checks every spec in `specs/`:

1. The spec files parse and only name types they declare.
2. Every spec has at least one implementation: a function with `@implements(module::name)` in the entry file (`src/main.fc`, else `src/lib.fc`) or a module it loads. Since 1.5 ( [#213](https://github.com/fastc-lang/fastC/issues/213)) `fastc build` and `fastc run` check this too, at every level; `[specs] unimplemented = "warn"` turns it into a warning in all three.
3. Every implementation meets its spec at its level: the entry file is proven as `fastc prove` would, and an implementation is `failing` when one of its `@ensures` is disproved, or, at V3 (the package's level, `--level`, or a `@verify` on the spec or the function), not proven. An `unknown` at V3 fails unless `[verification] allow_unknown = true`. Otherwise it is `proven` (every `@ensures` proven) or `runtime` (some checked at runtime, which V0 to V2 allow). Since 1.6 an implementation marked [`@stub`](../language/annotations.md#stub) (unfinished, #268) is `stub` below V3, whatever its `@ensures` and its deferred `@panics(never)`, and `failing` at V3.
4. Since 1.5, every `@example` of a spec is entailed by the spec's own contract ([Contracts](../language/contracts.md#spec-examples-example)). `underdetermined`, `contradicted`, `violates_requires` and `malformed` fail the check; `unknown` does not.
5. The approval gate: every spec item is approved in `specs.lock` (see below), and, since 1.5, when the project lists `[specs] approvers`, every approval is signed by one of them ([Signed approvals](#signed-approvals)), and the gate's own settings in `fastc.toml` are the approved ones ([The gate settings](#the-gate-settings)).

| Option | Description |
|---|---|
| `--json` | Print JSON (schema `fastc.spec_check.v1`) |
| `--level LEVEL` | Verification level, as for `fastc prove`. Default: the project's `[verification] default` |
| `--no-smt` | Skip the Z3 tier (syntactic tier only). Changes are then classified by the syntactic rule, which counts any changed clause as a weakening |
| `--since GIT_REF` | Also fail if `specs.lock` changed since this git ref (the change approves spec changes); see [CI recipe](#ci-recipe). Since 1.5, if the ref lists `[specs] approvers`, that list is the one used, a different list in the working tree fails, and a signed approval passes unless it weakens or removes a spec ([Signed approvals and `--since`](#signed-approvals-and-since)); and any change to the gate's settings since the ref fails, signed or not ([The gate settings](#the-gate-settings)) |
| `--run-examples` | Since 1.5. Also compile the entry file with a generated `main` that calls every implementation on its `@example` inputs, run it in `build/examples/`, and fail if one returns another value or traps. Needs a C compiler |
| `--prove-rlimit N`, `--prove-timeout-ms MS` | Solver bounds, as for `fastc prove` |

Exit status: 0 when everything passes; 1 when a spec has no implementation (unless `[specs] unimplemented = "warn"`), an implementation is failing, an example is not entailed, an example run does not pass (`--run-examples`), the gate fails (an unapproved item whose `[specs]` mode is `deny`, a tampered lock entry, or, since 1.5, an unattested one), with `--since` when `specs.lock` changed since the ref in a way that needs a sign-off, `[specs] approvers` changed since the ref, or (since 1.5) the gate's settings changed since the ref, or when the project does not compile.

The markdown report lists each spec with its canonical source and implementations, then the approval section. For a changed or weakened item it shows the approved and the current version, and for a weakening each clause that got weaker (with a counterexample when Z3 decided it):

```text
## Approval (specs.lock)

- **weakened** `math::clamp` (specs/math.fcs, error): weakened since it was approved
  - **clamp**: `ensures-weakened` (smt) `@ensures((result >= lo) && (result <= hi))`: the new contract allows a result this clause ruled out
    - counterexample: `hi = 2147483644, lo = -2147483648, result = 2147483646, x = 0`
  - approved:
    ...
  - now:
    ...
```

### JSON: `fastc.spec_check.v1`

```json
{
  "schema": "fastc.spec_check.v1",
  "passes": true,
  "level": "V2",
  "entry": "src/main.fc",
  "specs": [
    {
      "name": "math::clamp",
      "file": "specs/math.fcs",
      "source": "@requires(lo <= hi)\n@ensures((result >= lo) && (result <= hi))\nspec fn clamp(x: i32, lo: i32, hi: i32) -> i32;\n",
      "implemented": true,
      "examples": [],
      "implementations": [
        { "function": "clamp_a", "level": "V2", "status": "proven", "blocking": [] }
      ]
    }
  ],
  "gate": {
    "lock": "specs.lock",
    "method": "smt",
    "weakened": "deny",
    "changed": "deny",
    "unimplemented": "deny",
    "passes": true,
    "tampered": [],
    "items": [
      { "name": "math::clamp", "kind": "fn", "file": "specs/math.fcs", "state": "approved" }
    ]
  }
}
```

- `entry` is `null` when there is no `src/main.fc` or `src/lib.fc` (then every spec is unimplemented).
- `implementations[].blocking` lists the failing `@ensures` as `{id, goal, status}`.
- `examples` (since 1.5) lists each `@example` of the spec as `{function, example, status, alternative?, reason?}`, as in [`fastc prove`](prove.md#panicsnever-and-example); `function` is the spec's `module::name`.
- With `--run-examples`: `example_runs`, one `{function, example, outcome, got?}` per example run, where `outcome` is `pass`, `fail` (it returned `got`) or `trap` (a runtime check stopped it); `passes` is false unless every run passed.
- Weakening findings can also be `example-removed` (an example removed or edited) and `panics-removed` (`@panics(never)` dropped), since 1.5.
- `gate.lock` is `null` without a `specs.lock`; `gate.method` is `smt` when Z3 classified changes, else `syntactic`.
- An item that is not `approved` also has `severity` (`error` or `warning`), `approved` (the approved source, or `null`), `current` (the current source, or `null` when removed) and, when weakened, `findings` (each as in `fastc diff --format json`: `name`, `kind`, `method`, `clause`, `old`, `new`, `detail`, `counterexample`).
- With `--since`: `since` and `approved_in_change` (one line per lock entry added, changed or dropped since the ref). Since 1.5 also `needs_signoff` (the changes in `approved_in_change` that need a sign-off outside the agent's reach: all of them unless the ref lists approvers, else the removals and weakenings) and `approvers_changed` (a message when `[specs] approvers` differs from the ref's, else `null`); `passes` is false when `needs_signoff` is not empty or `approvers_changed` is set.
- Since 1.5: `gate.unimplemented` is the `[specs] unimplemented` mode. The gate's settings are an item named `policy` with `kind` `"policy"` and `file` `"fastc.toml"` (listed when they differ from the defaults or are recorded in `specs.lock`); when it is not `approved`, its `notes` list each setting that changed (`[specs] weakened: "deny" -> "warn" (relaxed)`), and `approved` / `current` are the recorded and current settings. Its `severity` is always `error`. With `--since`, `policy_changed` is a message when the gate's settings in `fastc.toml` differ from the ref's (else `null`), and a re-approved `[policy]` is always in `needs_signoff`.
- Since 1.5: `gate.approvers` is the list of approver identities, or `null` when the project lists none. An item has `approved_by` when its lock entry names an approver, and, when the project lists approvers, `attestation` (`valid`, `unsigned`, `rejected` or `unavailable`) with `attestation_detail` when it is not `valid`.

On a compile error, `--json` prints the usual diagnostic envelope (`status: "error"`, `diagnostics`).

## fastc spec list

Lists every spec with its doc comment, canonical source and the functions implementing it (found from the entry file; none if it does not compile), then the spec types. `--json` prints schema `fastc.spec_list.v1`:

```json
{
  "schema": "fastc.spec_list.v1",
  "specs": [
    {
      "name": "math::clamp",
      "file": "specs/math.fcs",
      "doc": ["`x` limited to the range `[lo, hi]`."],
      "source": "@requires(lo <= hi)\n...",
      "implementations": ["clamp_a", "clamp_b"]
    }
  ],
  "types": [
    { "name": "math::Pos", "file": "specs/math.fcs", "source": "type Pos = i32 where self > 0;\n" }
  ]
}
```

## fastc spec approve

Records the current specs as approved in `specs.lock`. **This is a human action: coding agents must never run it.** It prints every unapproved item (the approval section of `fastc spec check`), asks you to type `approve` on the terminal, and writes the lock: the selected items as they are now, removed items dropped, tampered entries replaced. Commit `specs.lock` together with the spec change.

| Option | Description |
|---|---|
| `--item NAME` | Approve only this item (`module::name`, or `policy` for the gate's settings, since 1.5). Repeatable. Default: every unapproved item |
| `--yes` | Don't ask for confirmation. Without a terminal, `approve` refuses unless this is given; use it only in a script a person runs (never from a coding agent). Anything that can run commands can pass `--yes`, so the prompt is not the control: list approvers so approvals must be signed ([Signed approvals](#signed-approvals)), and keep the CI check (THREAT_MODEL known hole 12) |
| `--key PATH` | Since 1.5. Sign each approval with this SSH key: a private key file, or a public key whose private half is in `ssh-agent`. Default, when the project lists `[specs] approvers`: git's `user.signingkey` if `gpg.format = ssh`. Without approvers, the signature is recorded but nothing checks it |
| `--as IDENTITY` | Since 1.5. The identity to sign as, as `[specs] approvers` lists it. Default: git's `user.email` |

It prints `Nothing to approve` when every item is approved. Items that are already approved keep their entries and signatures.

When the project lists approvers, `approve` refuses without a key (nothing is written). With a key and identity that are not a listed pair, it writes the lock and warns that `fastc spec check` and `fastc build` will reject the approval.

Without a terminal and without `--yes` (a coding agent's shell), `approve` refuses before anything else, with nothing written: "spec approval is a human step: run it in a terminal". Since 1.6 that refusal comes first, ahead of the key check, and neither it nor the refusal for a missing key under `--yes` names a flag (`--key`, `--as`, `--yes`) or git setting that would get a non-interactive caller further; at a terminal, the missing-key refusal says how to sign. The build's "spec changes need approval" error names no `approve` flag either. `--yes` stays the one documented non-interactive path, for a script a person runs (such as the CI signing step below); the controls against an agent passing it are signed approvals and CI, not the prompt.

## specs.lock

`specs.lock` lives next to `fastc.toml`. One `[[item]]` per spec item (each `spec fn` and spec `type`), sorted by name:

```toml
# specs.lock: the approved version of every spec item in specs/.
# Written by `fastc spec approve`, which a person runs after reviewing the
# change (`fastc spec check` shows it). Coding agents must never run
# `fastc spec approve` or edit this file.
version = 1

[[item]]
name = "math::clamp"
kind = "fn"
file = "specs/math.fcs"
hash = "sha256:d5f3b0b79941a16a6f9eeba4bf1b498f3588371d733f45ea2453429aafd1dc0b"
source = '''
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
'''
```

`source` is the item's canonical form (as `fastc fmt` prints it, without doc comments or comments) and `hash` is the SHA-256 of `source`. Each current item is compared with its entry:

| State | Meaning | Mode |
|---|---|---|
| `approved` | unchanged | |
| `new` | not in the lock | `changed` |
| `changed` | different, but not weaker | `changed` |
| `weakened` | an `@ensures` no longer implied, a `@requires` tightened, a refinement widened | `weakened` |
| `removed` | in the lock but no longer in `specs/` | `weakened` |
| `unlocked` | there is no `specs.lock` | `weakened` |
| `unattested` | since 1.5: unchanged, but the project lists approvers and the entry is not signed by one of them | always an error |

An entry whose `hash` does not match its `source` is reported as tampered: always an error, and the entry counts as absent.

Since 1.5, the lock also records the approved [gate settings](#the-gate-settings) in a `[policy]` table (`hash`, `source`, and when signed `approved_by` and `signature`), unless they are the defaults:

```toml
version = 2

# The approved settings of the spec gate in fastc.toml (since 1.5).
[policy]
hash = "sha256:c9afe654b30f816d9830262a51eea65ce4355fcc3bc15345194b5bd5b6795499"
source = '''
[specs]
weakened = "deny"
changed = "deny"
unimplemented = "deny"
approvers = []
[verification]
default = "V3"
release = "V3"
allow_unknown = false
[lints]
misleading_contracts = "warn"
'''
```

Since 1.5, a signed entry also has `approved_by` and `signature`, and the file is `version = 2` (fastC 1.4 does not read it). A lock without signatures or a `[policy]` stays `version = 1`:

```toml
version = 2

[[item]]
name = "math::clamp"
kind = "fn"
file = "specs/math.fcs"
hash = "sha256:d5f3b0b79941a16a6f9eeba4bf1b498f3588371d733f45ea2453429aafd1dc0b"
source = '''
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
'''
approved_by = "alice@example.com"
signature = '''
-----BEGIN SSH SIGNATURE-----
...
-----END SSH SIGNATURE-----
'''
```

Whether a change is a weakening is decided as in [`fastc diff`](diff.md#spec-weakening), with Z3 when it is on `PATH`.

## [specs] in fastc.toml

```toml
[specs]
weakened = "deny"   # weakened, removed, or no specs.lock
changed = "deny"    # new, or changed but not weaker
unimplemented = "deny"   # since 1.5: a spec no function implements
approvers = [       # since 1.5: approvals must be signed by one of these
    "alice@example.com sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29t...",
]
```

`weakened`, `changed` and `unimplemented` are each `"deny"` (default: the build fails) or `"warn"` (a warning on stderr). `unimplemented = "warn"` is for spec-first work, where a person approves a spec before anything implements it. Tampered and unattested lock entries always fail. `approvers` is described under [Signed approvals](#signed-approvals); without it, approvals are not signed. Since 1.5 every one of these settings is itself approved ([The gate settings](#the-gate-settings)).

The gate runs in `fastc build`, `fastc run` and `fastc spec check`, before the build cache is consulted, so a cached build never replays an earlier verdict. It does not run in `fastc compile`, `fastc check` or `fastc prove` on a single file, which keep working while a change waits for approval. A project with neither `specs/` nor `specs.lock` is unaffected.

## The gate settings

*Since 1.5, [#214](https://github.com/fastc-lang/fastC/issues/214).* Before 1.5, an author who could edit a spec could also edit `fastc.toml`: `[specs] weakened = "warn"` turned the weakened spec into a warning and the build stayed green, without touching `specs.lock`. The same went for lowering `[verification] default`, setting `allow_unknown = true`, or turning `[lints] misleading_contracts` back to `"warn"`.

Now these settings are part of what a person approves:

| Table | Keys |
|---|---|
| `[specs]` | `weakened`, `changed`, `unimplemented`, `approvers` |
| `[verification]` | `default`, `release`, `allow_unknown`, `allow_runtime_checks` (since 1.6; recorded only when `true`) |
| `[lints]` | `misleading_contracts` |

`fastc spec approve` records them in `specs.lock` (`[policy]`, under its SHA-256, and signed like an item when the project lists approvers); the default settings need no record. In `fastc build`, `fastc run` and `fastc spec check`, settings that differ from the approved ones (or, with no record, from the defaults) are an item named `policy`:

- `weakened` when at least one setting is looser: a mode from `"deny"` to `"warn"`, a lower level, `allow_unknown = true`, `allow_runtime_checks = true`, `approvers` emptied or given another key;
- `changed` otherwise (a stricter setting: going back to a looser one later would otherwise need no approval).

Either is an error whatever `[specs] weakened` and `changed` say, so a relaxed mode cannot excuse itself; so is a `[policy]` record edited by hand. Each setting that changed is listed:

```text
Error:   × spec changes need approval:
  │   gate settings `policy` (fastc.toml): the spec gate's settings in
  │ fastc.toml were relaxed and the change is not approved
  │     - [specs] weakened: "deny" -> "warn" (relaxed)
```

`fastc spec check --since REF` also compares the settings in `fastc.toml` with those at `REF`, and fails on any difference (`policy_changed`), and a re-approved `[policy]` always needs the out-of-band sign-off, even when a listed approver signed it. The ceiling of adaptive effort (`prove_rlimit_max`, since 1.6) is one: it decides how far a build retries an `unknown` obligation, so what it proves. The base solver budget (`prove_rlimit`, `prove_timeout_ms`) is not a gate setting: a smaller budget gives `unknown`, which keeps the runtime check and fails V3 unless `allow_unknown` is set. `fastc build --level` on the command line is not either: it is chosen by whoever runs the build, such as CI. A project with neither `specs/` nor `specs.lock` has no gate, so its settings are not approved by anyone; `fastc review` states each relaxed one.

**Migrating.** A project whose `fastc.toml` sets any of these to something other than the default fails its first 1.5 build with a `policy` item. A person reviews the settings and runs `fastc spec approve` (or `fastc spec approve --item policy`) once, and commits `specs.lock`.

## Signed approvals

*Since 1.5, [RFC 0009](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0009-attributable-spec-approvals.md).* A `specs.lock` hash is plain SHA-256: it shows that an entry was not edited by hand, not who approved it. To make approvals attributable, list the people (or the CI identity) who may approve, one OpenSSH `allowed_signers` line each (`identity`, optional options, key type, public key; the format git uses for SSH-signed commits):

```toml
[specs]
approvers = [
    "alice@example.com sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29t...",
    "bob@example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI...",
]
```

Then:

- `fastc spec approve --key ~/.ssh/id_ed25519_sk --as alice@example.com` signs each approval it records (`ssh-keygen -Y sign`, namespace `fastc-spec-approval`) over the item's name, kind, file, hash and the identity, and writes `approved_by` and `signature` into the entry. Without a key it refuses.
- `fastc spec check`, `fastc build`, `fastc run` and the MCP `spec_check` tool verify every approved entry with `ssh-keygen -Y verify` against the list. An entry that is unsigned, signed by an unlisted key, signed by a listed key for another identity, or changed after it was signed is `unattested`, and fails.
- Verification is local and offline. It needs OpenSSH 8.2 or later (`ssh-keygen`), and fails closed without it.

To adopt it in a project that already has a `specs.lock`, add `approvers` and have an approver run `fastc spec approve --key ...`; that signs every existing entry.

**Which key.** A signature shows that someone with the key approved. If the coding agent can use the key (an unencrypted key file, or a key loaded in an `ssh-agent` its shell can reach), it can approve. Use a FIDO security key (`ssh-keygen -t ed25519-sk`), which needs a touch for every signature, or keep the approver key out of the agent's session. Or let only CI sign, below.

### Signed approvals and `--since`

`fastc spec check --since REF` reads `[specs] approvers` from `fastc.toml` at `REF`. If `REF` lists approvers:

- that list is the one used to verify the entries, so a change cannot add its own key or delete the list; a list in the working tree that differs from it fails the check (`approvers_changed`), and needs the same out-of-band sign-off as before;
- a lock change that is signed by a listed approver passes, except a **removal** (there is no entry left to sign) and a **weakening** against the version approved at `REF`; those still need the sign-off (`needs_signoff`).

If `REF` lists no approvers, every lock change needs the sign-off, as before 1.5.

### Letting only CI sign

List a single CI identity, keep its private key as an Actions secret in an environment with required reviewers, and sign when a maintainer adds the `spec-approved` label:

```yaml
# .github/workflows/spec-sign.yml
name: sign spec approvals
on:
  pull_request_target:
    types: [labeled]

jobs:
  sign:
    # Same-repository branches only: the workflow pushes to the PR branch.
    if: >-
      github.event.label.name == 'spec-approved' &&
      github.event.pull_request.head.repo.full_name == github.repository
    runs-on: ubuntu-latest
    environment: spec-approval        # required reviewers; holds SPEC_SIGNING_KEY
    permissions:
      contents: write
    steps:
      # The commit that was labelled, not whatever was pushed after.
      - uses: actions/checkout@v4
        with:
          ref: ${{ github.event.pull_request.head.sha }}

      # A fastc you install, never one built from the PR.
      - name: Install fastc
        run: cargo install --locked --git https://github.com/fastc-lang/fastC --tag v1.5 fastc

      - name: Sign the approvals
        env:
          SPEC_SIGNING_KEY: ${{ secrets.SPEC_SIGNING_KEY }}
        run: |
          umask 077
          printf '%s\n' "$SPEC_SIGNING_KEY" > "$RUNNER_TEMP/spec_key"
          fastc spec approve --yes --key "$RUNNER_TEMP/spec_key" --as spec-bot@ci
          rm -f "$RUNNER_TEMP/spec_key"

      # Fails if the branch moved since the label was added.
      - name: Push specs.lock
        run: |
          git config user.name spec-bot
          git config user.email spec-bot@users.noreply.github.com
          git commit -am "Approve spec changes (signed by spec-bot@ci)"
          git push origin "HEAD:refs/heads/${{ github.event.pull_request.head.ref }}"
```

Two caveats. A push made with the workflow's `GITHUB_TOKEN` does not start other workflows, so the PR's required checks have to be re-run on the signed commit (or push with a GitHub App token). And `pull_request_target` runs with secrets: the workflow above runs no code from the PR (fastc reads the spec files and `specs.lock`; it compiles and runs nothing), and it must stay that way.

## fastc new --specs

`fastc new NAME --specs` adds `specs/clamp.fcs` (one spec), `src/clamp.fc` (its implementation), `mod clamp;` in the entry file and a `specs.lock` approving the example. Since 1.6 it also scaffolds the gate around it, as the recipe below describes:

- `[verification]` (`default` and `release` at V3) and `[specs]` (`weakened`, `changed` and `unimplemented` at `"deny"`, an empty `approvers` list) in `fastc.toml`, each setting commented. They are the gate's settings, so `specs.lock` records them as approved (its `[policy]`), like the example spec.
- `.github/workflows/specs.yml`: on every push to `main` and pull request, install fastc (the release the project was created with) and Z3, then `fastc verify --level V3`, `fastc spec check --level V3`, and, unless the pull request has the `spec-approved` label, `fastc spec check --since` the base branch and `fastc diff --deny-weakening` on every changed spec file. Make the `specs` job a required check.
- `.github/CODEOWNERS`: `/specs/`, `/specs.lock`, `/fastc.toml` and `/.github/` owned by `@OWNER`. Replace it with whoever approves spec changes and turn on "Require review from Code Owners".

Files that exist are left alone, and so is a `fastc.toml` that already has a `[verification]` or `[specs]` table. To require signed approvals, add approvers' keys to `[specs] approvers` and approve that change ([Signed approvals](#signed-approvals)).

## CI recipe

The local gate stops an agent from building an unapproved spec change, but an agent that can write to the repository can also edit `specs.lock`. Approval has to be a step the agent cannot take. On GitHub:

1. **CODEOWNERS** for the specification, with "Require review from Code Owners" on the protected branch:

    ```text
    # .github/CODEOWNERS
    /specs/      @your-org/spec-owners
    /specs.lock  @your-org/spec-owners
    /fastc.toml  @your-org/spec-owners
    ```

2. **A required check** that runs the workflow below. A pull request that changes `specs.lock` (that is, approves a spec change) fails unless it carries the `spec-approved` label, and every changed spec file is compared with its base version by `fastc diff --deny-weakening`. Only people with triage, write or admin access to the repository can add labels, so the agent must not run with such credentials. A label stays on the PR when more commits are pushed; with [signed approvals](#signed-approvals) each approval is also bound to the exact spec version and to a listed key, and a signed change that is not a weakening or a removal passes `--since` without the label.

```yaml
# .github/workflows/specs.yml
name: specs
on:
  pull_request:
    types: [opened, synchronize, reopened, labeled, unlabeled]

jobs:
  specs:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - name: Install z3 and fastc
        run: |
          sudo apt-get update && sudo apt-get install -y z3
          cargo install --locked --git https://github.com/fastc-lang/fastC --tag v1.4 fastc

      - name: Specs implemented, met and approved
        run: fastc spec check

      - name: No spec approvals without the spec-approved label
        if: ${{ !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: fastc spec check --since "origin/${{ github.base_ref }}"

      - name: No weakened spec files without the spec-approved label
        if: ${{ !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: |
          base="origin/${{ github.base_ref }}"
          status=0
          for f in $(git diff --name-only "$base"...HEAD -- specs | grep '\.fcs$' || true); do
            if ! git cat-file -e "$base:$f" 2>/dev/null; then
              continue  # a new spec file: nothing to weaken
            fi
            git show "$base:$f" > /tmp/base.fcs
            if [ -f "$f" ]; then
              fastc diff /tmp/base.fcs "$f" --deny-weakening || status=1
            else
              echo "spec file $f was removed"; status=1
            fi
          done
          exit $status
```

With the label, the PR still has to pass `fastc spec check`, which needs the new `specs.lock` to match the specs: a maintainer reviews the change, runs `fastc spec approve`, commits the lock, and applies the label.

Other CI systems: run `fastc spec check` always, and `fastc spec check --since <base>` unless an approval that only maintainers can give is present.

## For agents

Use `fastc spec check` (or the MCP `spec_check` tool) to see whether every spec is implemented, met and approved. Never edit `specs/`, `specs.lock`, or `[specs]`, `[verification]` or `[lints]` in `fastc.toml` to make it pass (since 1.5 the gate rejects a changed setting anyway), never drop an `@implements`, never run `fastc spec approve`, and never sign anything with a key you find (an `unattested` item means an approval is missing a listed approver's signature: report it); if a spec looks wrong, stop and tell the user what you would change and why. The MCP server deliberately has no tool that approves spec changes.
