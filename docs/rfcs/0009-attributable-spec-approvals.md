# RFC: Attributable spec approvals

- Author(s): fastC maintainers
- Discussion: [#209](https://github.com/fastc-lang/fastC/issues/209) (THREAT_MODEL hole 12); builds on [RFC 0002](0002-spec-files.md) (#62)
- Status: draft (implemented for 1.5 on the `feat/attributable-approvals` branch for review)

## Summary

A project can list who may approve spec changes, in `fastc.toml`:

```toml
[specs]
approvers = [
    "alice@example.com sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29t...",
    "spec-bot@ci ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI...",
]
```

When it does, `fastc spec approve` signs each approval with an SSH key (`--key`, else git's SSH signing key) and records `approved_by` and `signature` in the `specs.lock` entry. `fastc spec check` and `fastc build` verify every entry with `ssh-keygen -Y verify` against the list. An entry that is unsigned, signed by an unlisted key, or signed for another identity or another version is **unattested**, which is always an error. So `fastc spec approve --yes` run by an agent no longer approves anything: without a key it refuses, and with a key that is not listed the approval is written but rejected. With `--since REF`, the list is the one at `REF`, so a change cannot add its own key or delete the list. A signed change that is not a weakening then needs no separate sign-off; weakenings and removals still do. Projects that list no approvers behave exactly as in 1.4.

## Motivation

RFC 0002 made approval a recorded, human step: `specs.lock` holds the approved version of every spec item, and `fastc spec approve` writes it after asking someone to type `approve`. But the record is not attributable. Its hash is plain SHA-256, so anything that can run commands can approve:

```bash
# an agent, after weakening specs/arith.fcs so its body can pass
fastc spec approve --yes
fastc build   # green
```

THREAT_MODEL hole 12 says so. The only real control today is CI: `fastc spec check --since <base>` fails on any lock change unless the PR carries a label only maintainers can apply, plus CODEOWNERS on `specs/` and `specs.lock`. That works on GitHub with branch protection, but has three gaps:

1. **Locally nothing holds.** An agent's `--yes` turns `fastc build` and `fastc spec check` green on the developer's machine, which is where the agent decides whether it is done.
2. **The label is not bound to content.** Once `spec-approved` is on a PR, a later push that changes `specs.lock` again is still labelled. Removing the label on every push takes extra automation.
3. **The lock does not say who approved.** "Whoever last touched the file in git" is the only answer, and after a squash merge that is whoever pressed the button.

## Design

### Who may approve: `[specs] approvers`

`approvers` is a list of OpenSSH `allowed_signers` lines, the format git uses for `gpg.ssh.allowedSignersFile`: an identity (principal), optional options, a key type and a public key. Any key type `ssh-keygen` signs with is accepted, including FIDO keys (`sk-ssh-ed25519@openssh.com`, `sk-ecdsa-sha2-nistp256@openssh.com`). A malformed line is an error when the manifest is used. An empty or missing list means approvals are not signed, as in 1.4.

We chose SSH signatures over the alternatives below because they are:

- **offline**: `ssh-keygen -Y sign` / `-Y verify` (OpenSSH 8.2, 2020; shipped with every current Linux distribution, macOS and Git for Windows) needs no network, no certificate authority and no account;
- **already set up by many developers**, since git signs commits with the same keys;
- **able to require a human**: a FIDO key needs a physical touch for every signature, which no process on the machine can provide.

### What is signed

For each lock entry, in the namespace `fastc-spec-approval` (so a signature made for git or another tool does not verify):

```text
fastc spec approval v1
item: math::clamp
kind: fn
file: specs/math.fcs
hash: sha256:d5f3b0b7...
approver: alice@example.com
```

`hash` is the entry's existing SHA-256 of the canonical source, so the signature covers the approved contract. Doc comments are not part of it, as before.

### `specs.lock` version 2

A signed entry has two more fields:

```toml
version = 2

[[item]]
name = "math::clamp"
kind = "fn"
file = "specs/math.fcs"
hash = "sha256:d5f3b0b7..."
source = '''
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
'''
approved_by = "alice@example.com"
signature = '''
-----BEGIN SSH SIGNATURE-----
U1NIU0lHAAAAAQAAADMAAAALc3NoLWVkMjU1MTkAAAAg...
-----END SSH SIGNATURE-----
'''
```

The file says `version = 2` only when an entry is signed, so a lock without signatures is still readable by fastC 1.4. fastC 1.5 reads both versions.

### `fastc spec approve --key PATH --as IDENTITY`

- `--key` is a private key file, or a public key whose private half is in `ssh-agent` (as `ssh-keygen -Y sign` accepts). Default, when the project lists approvers: git's `user.signingkey` if `gpg.format = ssh`.
- `--as` is the identity to sign as, as listed. Default: git's `user.email`.
- When the project lists approvers and no key is given or configured, `approve` refuses and writes nothing.
- The approved items are signed; entries that are already approved keep their signatures. An unattested item counts as unapproved, so `fastc spec approve --key ...` also signs a lock written before the project listed approvers.
- If the key and identity are not a listed pair, the lock is written (the item was unapproved before and is still not accepted) and a warning says that `fastc spec check` will reject it.
- `--key` also works in a project without approvers: the entry records `approved_by` and the signature, but nothing verifies them.

### The gate

`compare` (the 1.4 gate) runs first. Then, when the project lists approvers, each `approved` item's lock entry is verified, and fails as:

| Attestation | Meaning |
|---|---|
| `valid` | `ssh-keygen -Y verify` accepted the signature for `approved_by` |
| `unsigned` | no `approved_by` or `signature` |
| `rejected` | the signature does not verify for that identity with any listed key: the identity is not listed, the key is not that identity's, or the entry changed after signing |
| `unavailable` | `ssh-keygen` could not run; fails closed |

Anything but `valid` makes the item `unattested` (a new state), which is an error whatever `[specs] weakened` / `changed` say. The gate runs in `fastc build`, `fastc run`, `fastc spec check` and the MCP `spec_check` tool, as before.

`fastc spec check --json` (`fastc.spec_check.v1`, additive): `gate.approvers` lists the principals (or `null`); each item has `approved_by` when its entry has one and `attestation` when the project lists approvers, plus `attestation_detail` when it is not `valid`. The markdown report ends with the list of approvers and who signed.

### `--since REF` in CI

With `--since`, `fastc spec check` reads `[specs] approvers` from `fastc.toml` at `REF` (with `git show`):

- If `REF` lists approvers, that list is used to verify, whatever the working tree says. A list that differs at `HEAD` is reported as `approvers_changed` and fails: adding an approver goes through the same out-of-band sign-off as before (the `spec-approved` label and CODEOWNERS).
- Each lock change since `REF` is then classified. When `REF` lists approvers, a new or changed entry that verifies is attributable and passes by itself. Two kinds still need the out-of-band sign-off:
  - a **removal**, because there is no entry left to sign;
  - a **weakening** against the version approved at `REF` (decided by `spec_diff`, with Z3 when available). This keeps two independent controls on the dangerous direction, and it stops an old signed version from being replayed to undo a later strengthening.
- When `REF` lists no approvers, every lock change needs the sign-off, as in 1.4.

JSON adds `needs_signoff` (the changes that still need it) and `approvers_changed` next to the existing `approved_in_change`.

### Recipes

**Maintainers sign locally.** Each maintainer lists a FIDO key (`ssh-keygen -t ed25519-sk`) and approves with `fastc spec approve --key ~/.ssh/id_ed25519_sk`. The touch is the human step. A key with a passphrase that is not cached in an agent the coding agent can reach is the next best choice.

**Only CI signs.** List one key whose private half is an Actions secret in a protected environment. A workflow that runs when the `spec-approved` label is added checks out the exact commit that was labelled, runs `fastc spec approve --yes --key "$KEY_FILE" --as spec-bot@ci` with a fastC it installs itself (never the PR's), and pushes the lock only if the branch has not moved since. Only people who can add labels (and pass the environment's required reviewers) cause a signature, and the signature covers the reviewed content, not whatever is pushed after the label. `cli/spec.md` has the workflow and its caveats.

Either way CODEOWNERS on `fastc.toml`, `specs/` and `specs.lock` and the `--since` check remain the CI backstop.

## Verification and soundness

Unchanged. The approval gate decides whether a spec is the one a person signed off, not whether code meets it. No obligation, runtime check or proof depends on it.

## Threat analysis

What this closes, against an agent that can run commands in the repository but cannot use an approver's key:

- `fastc spec approve --yes` (no key): refused.
- `--yes` with the agent's own key, as itself or as a listed identity: written, rejected (`rejected`).
- Editing an entry by hand, with or without fixing its hash, or copying another entry's signature: rejected (the signature covers name, kind, file, hash and identity).
- Deleting `[specs] approvers` or adding its own key: passes locally, fails `--since` in CI (the base's list is used and `approvers_changed` fails).
- Removing a spec with its lock entry, or replaying an older signed version that is weaker: fails `--since` without the sign-off.

What it does not close (THREAT_MODEL hole 12 stays open, narrowed):

- **A key the agent can use is a key the agent can approve with.** If the developer's approver key is an unencrypted file or is loaded in an `ssh-agent` the agent's shell can reach, the agent can sign. Use a FIDO key or keep the approver key out of the agent's session.
- **Locally, the trust root is the working tree's `fastc.toml`.** An agent that edits it can make the local check pass; only `--since` against a protected base catches that. The same is true of any check that reads configuration from the repository. Since [#214](https://github.com/fastc-lang/fastC/issues/214) the gate's settings, the approver list included, are recorded in `specs.lock` and signed like an item, and `--since` fails on any change to them, signed or not; an agent that rewrites the list can still sign the new record with its own key locally, so `--since` remains the check that matters.
- **Replay of a non-weaker older version.** A signature stays valid for its exact version until its key is removed from the list. Returning an item to an earlier, signed version that is not weaker than the current one passes `--since`. Binding a signature to the version it replaces is listed below.
- **Key compromise and revocation** are handled by editing the list, nothing more. There is no timestamp or transparency log.

## Fit with DIRECTION.md

- **No silent weakening of guarantees**: an approval now names who made it, and an approval no listed person made fails the build.
- **Agents implement specs; people own them**: the step an agent must not take now needs something it does not have (a key), rather than only a convention and a CI label.
- **Machine-readable before human-pretty**: `approved_by`, `attestation`, `needs_signoff` and `approvers_changed` are JSON fields.
- **Not a large language**: no language change; one manifest key, two lock fields, two flags.

## Compatibility

Additive, for 1.5, per [VERSIONING.md](../../VERSIONING.md):

- `[specs] approvers` is optional. Without it nothing changes, and `specs.lock` stays version 1.
- A signed lock is version 2, which fastC 1.4 rejects with "unsupported version 2". A project that adopts approvers needs fastC 1.5 everywhere it builds.
- New CLI flags (`approve --key`, `--as`), new gate state `unattested`, new JSON fields. No field is removed or changes meaning. `--since` with a base that lists no approvers behaves as in 1.4.
- `specgate::SpecsConfig` is no longer `Copy` (it holds the list); `specgate::LockEntry` and `GateItem` have new fields.

## Cost

- **Runtime**: one `ssh-keygen -Y verify` process per approved item per `fastc build` / `fastc spec check`, only in projects that list approvers (a few milliseconds each).
- **Dependency**: OpenSSH 8.2 or later at run time, only for those projects. Verification fails closed without it.
- **Code**: one module (`approvals.rs`, signing and verification through `ssh-keygen`), the lock fields, the gate state, and `--since` classification.

## Alternatives

- **Signed git commits (`git verify-commit`) on the commit that changed `specs.lock`.** Needs the history (shallow clones break it), has to find which commit introduced each entry, and is lost on squash or rebase merges, where the commit on the base branch is signed by the forge (GitHub's web-flow key) or not at all. Signing the entry itself survives any history rewrite and needs no git. It uses the same keys.
- **Approvals only from a CI workflow, verified as a GitHub artifact attestation or a sigstore keyless signature.** Ties approval to an identity no local process has, which is strong, but needs the network (Fulcio, Rekor) to verify and works only on that forge. The CI recipe above gets the same property with an ordinary key held as a secret, and verifies offline. Sigstore-keyed approvers (an identity regexp and issuer, verified with `cosign`) can be added as another kind of `approvers` entry later without changing the lock format.
- **GPG / OpenPGP signatures.** Heavier tooling and key management; SSH keys are what developers already have, and git supports both.
- **The label alone (status quo).** Not bound to content, not attributable, nothing local.
- **Refuse `--yes`.** Scripts a person runs need it, and refusing it would not stop an agent from writing the file directly.

## Unresolved questions

- **Bind each signature to the version it replaces** (`supersedes = "<old hash>"` in the signed message), so a replayed older version fails even when it is not weaker. That makes several local approvals before one commit awkward (each would supersede the previous uncommitted one), which is why it is not in this RFC.
- **Signed removals** (a tombstone entry), so a signed removal needs no separate sign-off.
- **Approvals of the approver list itself**: today a change to `[specs] approvers` always needs the out-of-band sign-off. A change signed by an existing approver could be accepted instead.
- **A quorum** (two approvers for a weakening).
- **Sigstore identities** as approvers, as above.
