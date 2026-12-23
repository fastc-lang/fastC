# Language Server

`fastc-lsp` is fastC's Language Server Protocol server. Any LSP-capable editor can use it; [Editor Setup](editor-setup.md) shows how to start it from VS Code, Neovim, Emacs and Helix. This page describes what it shows and how it stays fast.

Build it with `cargo build --release -p fastc-lsp` (or `cargo install --path crates/fastc-lsp`). It talks JSON-RPC over stdin and stdout and needs no arguments. Put `z3` on `PATH` to get the SMT tier, as for `fastc prove`; without it only the syntactic and interval tiers run.

## What runs, and when

The server runs two analyses on every open `.fc` file:

1. **Check**, on every edit: `fastc check`, plus the fix-its the compiler registers while checking (the edits `fastc fix` applies). Compile errors are published at once.
2. **Prove**, in the background, once the check is clean and the file has not changed for a short while: `fastc prove`, at the project's verification level and with its proof budget (`[verification] default`, `prove_rlimit` and `prove_timeout_ms` in `fastc.toml`; V2 and the default budget outside a project). It runs off the editor's request thread, one proof at a time, and goes through the same on-disk proof caches as `fastc prove` (`.fastc/cache/` at the project root), so after the first run only changed functions are re-proven. A proof of a version that has since been edited is discarded.

A module file of a project (any `.fc` file the project's `src/main.fc` or `src/lib.fc` loads with `mod name;`) is checked and proven through the project's entry file, with the text of every open document in place of what is on disk, so its references to other modules resolve; its own errors and obligations are shown at their place in it, and errors in other files at its top, naming the file (since 1.6 (unreleased), #253). Before, a module file was checked on its own, and every reference to another module was reported as an undefined name. Checks go module by module, as `fastc check` does ([Checking module by module](../cli/compile.md#checking-module-by-module)), so a check after an edit re-checks the edited module and those that call into it.

Hover and code actions read the results of the last check and proof of the document's current version. They never start the prover.

Spec files (`specs/*.fcs`) get their own diagnostics, hovers and navigation, read-only (see [Spec files](#spec-files)). Other files are ignored. Your editor has to send `.fcs` files to the server too: map the extension to the same language as `.fc` (in Neovim, `autocmd BufRead,BufNewFile *.fc,*.fcs set filetype=fastc`; in Helix, `file-types = ["fc", "fcs"]`).

## Diagnostics

Since 1.4, besides compile errors:

- **Disproved obligations** are warnings on the clause (or call) they belong to. The message is the one `fastc prove` prints, with the obligation ID and the counterexample, followed by what to do about it:

  ```text
  PO-40be07478c fn `transfer` ensures `result >= 0`: disproved (counterexample amount=1 balance=0 result=-1)
  help: add `@requires(amount <= balance)` to `transfer`; Z3 confirmed it makes the goal hold
  ```

- **V3 blockers** are errors: every obligation that would fail `fastc build` at the project's level, the same set as the `blocking` list of `fastc prove`'s verdict. At V3 that is every obligation other than a `@requires` clause that is not `proven` (`unknown` only if `allow_unknown` is off); below V3, those in functions marked `@verify(V3)`. The message starts with `not proven at V3:`.

Each of these diagnostics has code `fastc::verify::disproved` or `fastc::verify::v3`, and `data: {"obligation": "PO-..."}`.

## Hover

Since 1.4, hovering a function's name, at its definition or at a call, in the same file or in a module of the project, shows:

- its signature and doc comment;
- the capabilities it takes (`Cap*` parameters), its `@verify` level and other annotations;
- each `@requires` and `@ensures` with its obligation's ID and status from the last proof: `proven` with the tier that proved it (`syntactic`, `interval`, `smt`), `checked at runtime on entry`, `entry check removed: proven at every call site`, `unknown`, or `disproved` with its counterexample and, when Z3 confirmed one, the `@requires` that repairs it. A `@requires` also lists how its call sites fared (`call sites: 3 proven, 1 runtime`).

For example:

```text
fn transfer(balance: i64, amount: i64) -> i64
Moves `amount` out of `balance`.

capabilities: none

contracts:
- `@requires(balance >= 0)` `PO-333f10f161` entry check removed: proven at every call site; call sites: 1 proven
- `@requires(amount >= 0)` `PO-4511935fce` entry check removed: proven at every call site; call sites: 1 proven
- `@ensures(result >= 0)` `PO-40be07478c` disproved, counterexample `amount=1 balance=0 result=-1`; Z3-verified repair: `@requires(amount <= balance)` (Quick Fix)
```

While the background proof is running the hover says so; if the file has errors it says the status is unavailable.

Since 1.6, hovering a local bound without a type (`let n = vec::len(v);`, see [Compact bodies](../language/compact-bodies.md)), at the binding or at a later use in the same function, shows the type the compiler inferred: `let n: usize`.

Hovering a standard library function (`math::abs_i32`, or a bare call of an imported one) shows its `fastc doc` entry: signature, capabilities, contracts and documentation. Hovering a type alias shows its definition, and for a refined type (`type Port = u16 where self > 0;`) its predicate. Keywords, primitive types and builtins have short descriptions.

## Code actions

Since 1.4:

- **Fix-its.** Every fix-it the compiler offers is a Quick Fix on its diagnostic: inserting a missing `;`, parenthesising chained binary operators, and moving a contract or annotation written inside a function body above the `fn` line (`E_CONTRACT_IN_BODY`). "fastc fix: apply all fix-its" (kind `source.fixAll.fastc`) applies them all, as `fastc fix` does (without its formatting pass; use `fastc fmt` for that).
- **Suggested `@requires`.** A disproved `@ensures` for which fastC found a precondition, and Z3 confirmed that it makes the postcondition hold, gets "Add @requires(...) to `f`", which inserts the clause above the function. After the edit, the next background proof shows the obligation `proven`.

These rules hold for every action: none deletes, changes or weakens an existing `@ensures` (a fix-it that moves one re-inserts it unchanged); none edits anything but the `.fc` file it was computed for (never a spec file or `specs.lock`); and none adds a `@requires` to a function with `@implements` (since 1.4). Each edit names the document version it was computed against, so an editor does not apply it to text that has changed since.

## Spec files

Since 1.4, the server understands [spec files](../cli/spec.md) and `@implements`. None of it ever writes `specs.lock` or a spec file: there is no code action on a spec file, so nothing in the editor approves a spec change (that is `fastc spec approve`, a step for a person) or edits a spec clause.

**Diagnostics on a `.fcs` file**, as you type:

- Parse and validation errors, the ones `fastc spec check` reports: `spec files cannot import`, a type the spec file does not declare (a spec cannot name a type from `src/`), a name declared twice, a refined type used where its predicate cannot become a clause.
- A warning (`fastc::spec::unimplemented`) on every `spec fn` that no function in the project's `.fc` files implements, since `fastc spec check` fails on it. It goes away as soon as an open or saved source adds the `@implements`.
- Information (`fastc::spec::gate`, `data: {"spec", "state"}`) on every item, saying where it stands against `specs.lock`, as `fastc build` decides it: `approved`, `new`, `changed` (not weaker), `weakened` (with the clause that got weaker; decided by Z3 when it is on `PATH`), `unlocked` (no `specs.lock`), and, at the top of the file, `removed` items and hand-edited (tampered) lock entries. For an unapproved item the message says whether `fastc build` fails or warns under `[specs]` in `fastc.toml`.

A `.fc` file's check reads spec files from disk, so after editing a spec, save it: the server then re-checks the project's open files.

**Diagnostics on an implementation.** A clause a function gets from its spec is written in the spec file, so when it is disproved (or blocks at V3) the diagnostic is on the function's `@implements(...)`, marked `(spec clause from specs/math.fcs)`. For any disproved obligation of an implementation, the help says to fix the body: an implementation cannot add a `@requires` its spec does not imply, so the "Add @requires" Quick Fix is not offered for it either.

**Hover.** On a function with `@implements(math::clamp)`, the contract list is the merged one the compiler proves: the spec's clauses first, each marked `from specs/math.fcs`, then the function's own; the hover names the spec and its line. On a `spec fn`, the hover shows its signature, doc comment and contract (refined parameter and return types as the clauses they add), its approval state, and each implementation with its file and how it fares in the last background proofs: `proven`, `runtime` or `failing` (with the failing `@ensures`) at its level, as `fastc spec check` reports it. An implementation in a file that is not open shows "not proven yet: open its file to prove it".

```text
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32
`math::clamp` in `specs/math.fcs`

contract:
- `@requires(lo <= hi)`
- `@ensures((result >= lo) && (result <= hi))`

approval (`specs.lock`): approved

implementations:
- `clamp_fast` in `src/main.fc`: proven at V2
- `clamp_wrong` in `src/main.fc`: failing at V2; `PO-e4cdfe2bc5` `@ensures((result >= lo) && (result <= hi))` disproved
```

**Navigation.** Go to definition on the path in `@implements(math::clamp)` opens the `spec fn` in `specs/math.fcs`. From a `spec fn`'s name, go to definition, go to implementation and find references list the functions implementing it (references also list the spec itself when the editor asks for declarations); find references on an `@implements(...)` path does the same. Go to definition on a type in a spec signature goes to its declaration.

**Formatting.** Format Document runs `fastc fmt`: `fastc::fmt::format_spec` on a `.fcs` file, `fastc::fmt::format` on a `.fc` file. It does nothing on a file that does not parse.

## Settings

The server reads `initializationOptions`:

| option | default | meaning |
|---|---|---|
| `prove` | `true` | Run the background proof. With `false`, only the check runs, and hovers show no obligation status. |
| `proveDebounceMs` | `500` | How long a document must be unchanged before it is proven. |

## For editor integrations

After each background proof the server sends a `fastc/proved` notification:

```json
{"uri": "file:///.../src/main.fc", "version": 3, "level": "V2", "z3": true,
 "proven": 4, "runtime": 3, "unknown": 0, "disproved": 1, "blocking": 0}
```

`blocking` is the number of obligations that would fail `fastc build` at `level`. An editor can show these counts in a status bar.
