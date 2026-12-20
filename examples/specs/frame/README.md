# Spec files: one spec, two implementations, proven at V3

Since fastC 1.4 (unreleased). This project keeps its specification apart
from its code:

- `specs/frame.fcs` is the spec: `spec fn payload_end` with its
  `@requires` / `@ensures` and no body, plus the refined type `BufLen`
  (its predicate becomes a `@requires` of every implementation). It is
  owned by people.
- `specs.lock` records the approved version of each spec item. Only
  `fastc spec approve`, run by a person, writes it.
- `src/frame.fc` and `src/frame_wide.fc` are two implementations. Each
  says `@implements(frame::payload_end)`, so the spec's contracts are its
  contracts.
- `fastc.toml` sets `[verification] default = "V3"`: every `@ensures`
  must be proven, or the build fails.

```sh
fastc spec check     # both implementations proven at V3; specs.lock approves the spec
fastc run            # builds (the gate passes) and runs; exit code 0
fastc spec list      # the spec, its contract and who implements it
```

## What an agent cannot do quietly

Say an agent can't prove an implementation and drops the clause that
pins the result (`@ensures((len > (buf_len - offset)) || ...)`) from
`specs/frame.fcs`:

- `fastc build` fails before compiling: `spec frame::payload_end
  (specs/frame.fcs): weakened since it was approved; ensures-weakened ...`.
- `fastc spec check` shows the approved and current versions and the
  clause that got weaker, with a Z3 counterexample.
- `fastc diff <old>.fcs specs/frame.fcs --deny-weakening` exits 1.

Editing `specs.lock` by hand to match doesn't help: each entry carries the
SHA-256 of its source, and a mismatch is reported as `tampered`. An agent
that rewrites both the spec and a consistent lock entry is caught in CI,
where a change to `specs.lock` needs a human sign-off
(`fastc spec check --since <base>`, CODEOWNERS); see the spec files page
of the docs. `fastc spec approve` refuses to run without a terminal, and
the MCP server has no tool for it.

`crates/fastc/tests/spec_files.rs` runs these steps on a copy of this
project.
