# Language Server

`fastc-lsp` is fastC's Language Server Protocol server. Any LSP-capable editor can use it; [Editor Setup](editor-setup.md) shows how to start it from VS Code, Neovim, Emacs and Helix. This page describes what it shows and how it stays fast.

Build it with `cargo build --release -p fastc-lsp` (or `cargo install --path crates/fastc-lsp`). It talks JSON-RPC over stdin and stdout and needs no arguments. Put `z3` on `PATH` to get the SMT tier, as for `fastc prove`; without it only the syntactic and interval tiers run.

## What runs, and when

The server runs two analyses on every open `.fc` file:

1. **Check**, on every edit: `fastc check`, plus the fix-its the compiler registers while checking (the edits `fastc fix` applies). Compile errors are published at once.
2. **Prove**, in the background, once the check is clean and the file has not changed for a short while: `fastc prove`, at the project's verification level and with its proof budget (`[verification] default`, `prove_rlimit` and `prove_timeout_ms` in `fastc.toml`; V2 and the default budget outside a project). It runs off the editor's request thread, one proof at a time, and goes through the same on-disk proof caches as `fastc prove` (`.fastc/cache/` at the project root), so after the first run only changed functions are re-proven. A proof of a version that has since been edited is discarded.

Hover and code actions read the results of the last check and proof of the document's current version. They never start the prover.

Files that are not `.fc` sources (`.fcs` specification files, for example) are ignored: no diagnostics, hovers or code actions.

## Diagnostics

Since 1.4 (unreleased), besides compile errors:

- **Disproved obligations** are warnings on the clause (or call) they belong to. The message is the one `fastc prove` prints, with the obligation ID and the counterexample, followed by what to do about it:

  ```text
  PO-40be07478c fn `transfer` ensures `result >= 0`: disproved (counterexample amount=1 balance=0 result=-1)
  help: add `@requires(amount <= balance)` to `transfer`; Z3 confirmed it makes the goal hold
  ```

- **V3 blockers** are errors: every obligation that would fail `fastc build` at the project's level, the same set as the `blocking` list of `fastc prove`'s verdict. At V3 that is every obligation other than a `@requires` clause that is not `proven` (`unknown` only if `allow_unknown` is off); below V3, those in functions marked `@verify(V3)`. The message starts with `not proven at V3:`.

Each of these diagnostics has code `fastc::verify::disproved` or `fastc::verify::v3`, and `data: {"obligation": "PO-..."}`.

## Hover

Since 1.4 (unreleased), hovering a function's name, at its definition or at a call, in the same file or in a module of the project, shows:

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

Hovering a standard library function (`math::abs_i32`, or a bare call of an imported one) shows its `fastc doc` entry: signature, capabilities, contracts and documentation. Hovering a type alias shows its definition, and for a refined type (`type Port = u16 where self > 0;`) its predicate. Keywords, primitive types and builtins have short descriptions.

## Code actions

Since 1.4 (unreleased):

- **Fix-its.** Every fix-it the compiler offers is a Quick Fix on its diagnostic: inserting a missing `;`, parenthesising chained binary operators, and moving a contract or annotation written inside a function body above the `fn` line (`E_CONTRACT_IN_BODY`). "fastc fix: apply all fix-its" (kind `source.fixAll.fastc`) applies them all, as `fastc fix` does (without its formatting pass; use `fastc fmt` for that).
- **Suggested `@requires`.** A disproved `@ensures` for which fastC found a precondition, and Z3 confirmed that it makes the postcondition hold, gets "Add @requires(...) to `f`", which inserts the clause above the function. After the edit, the next background proof shows the obligation `proven`.

Two rules hold for every action: none deletes, changes or weakens an existing `@ensures` (a fix-it that moves one re-inserts it unchanged), and none edits anything but the `.fc` file it was computed for. Each edit names the document version it was computed against, so an editor does not apply it to text that has changed since.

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
