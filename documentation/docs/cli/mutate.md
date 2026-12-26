# fastc mutate

Check that a contract is strong enough: change the body of a proven function in small, plausible ways, re-prove each changed version, and report the ones the contract still accepts.

```bash
fastc mutate [FILE] [--function NAME] [--max N] [--jobs N] [--prove-rlimit N] [--prove-timeout-ms MS] [--level LEVEL] [--json] [--fail-on-survivors]
```

A proof is only as good as its specification. `@ensures(result >= 0)` on a function that should return a sum is true, so it is proven, but it is also true of `return a;`. `fastc prove` cannot tell you that; `fastc mutate` can. Each changed body is a *mutant*. A mutant whose `@ensures` still verify **survived**: it is a spec gap, a wrong body the contract does not rule out.

Without `FILE`, inside a project, it mutates the whole project (since 1.6): `src/main.fc` (or `src/lib.fc`) and every module file it loads (`mod port;` loads `src/port.fc`), like `fastc verify`, `fix` and `fmt`. A module function's mutants are proven in the whole program, with the mutated module text in place of the file on disk, so their obligation IDs and verdicts are the ones `fastc verify` reports, and a survivor's line is in the module file (`SURVIVED port::parse_port#3 flip-comparison (src/port.fc line 15)`). With `FILE`, only that file's own functions are mutated, the file compiled on its own (before 1.6, the no-argument run did this for `src/main.fc` and skipped module files). Z3 must be on `PATH`: without it few `@ensures` are proven, and only functions whose `@ensures` are all proven are mutated.

## Options

| Option | Description |
|---|---|
| `--function NAME` | Only this function (`f`, or `mod::f` inside a module). A bare `f` also finds the one `mod::f` of that name. Since 1.6 a name that matches no function is an error that lists the closest names (`did you mean `port::parse_port`?`), instead of an empty run |
| `--max N` | At most `N` mutants per function: the first `N` in source order |
| `--jobs N` | Threads proving mutants. Default: the number of CPUs |
| `--prove-rlimit N` | Z3 resource limit per query, the deterministic proof budget (default 10000000, or `prove_rlimit` in fastc.toml) |
| `--prove-timeout-ms MS` | Wall-clock safety net per query (default 60000); `--budget` is a deprecated alias |
| `--level LEVEL` | Verification level, as for [`fastc prove`](prove.md) |
| `--json` | Print the report as JSON (schema `fastc.mutate.v1`) |
| `--fail-on-survivors` | Exit with status 1 if any mutant survives |

## Example

```fastc
@requires(a >= 0)
@requires(b >= 0)
@requires(a <= 1000)
@requires(b <= 1000)
@ensures(result >= 0)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(2, 3);
}
```

```text
$ fastc mutate main.fc
add: 6 mutants: 2 killed, 4 survived, 0 inconclusive, 0 stillborn; score 33% (2/6)
  SURVIVED add#2 return-parameter (line 7): return `a` instead of `(a + b)`
    @@ -7 +7 @@
    -    return (a + b);
    +    return a;
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
  SURVIVED add#3 return-parameter (line 7): return `b` instead of `(a + b)`
    @@ -7 +7 @@
    -    return (a + b);
    +    return b;
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
  SURVIVED add#4 replace-operand (line 7): operand `a` to `b`
    @@ -7 +7 @@
    -    return (a + b);
    +    return (b + b);
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
  SURVIVED add#6 replace-operand (line 7): operand `b` to `a`
    @@ -7 +7 @@
    -    return (a + b);
    +    return (a + a);
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
1 function(s) mutated: 2 killed, 4 survived; mutation score 33%
Each survivor is a change to the body that the contract does not rule out. Strengthen the @ensures (ask before changing a contract), or confirm the behaviour really is unspecified.
```

With `@ensures(result == (a + b))` instead, every mutant is killed:

```text
$ fastc mutate main.fc --fail-on-survivors
add: 6 mutants: 6 killed, 0 survived, 0 inconclusive, 0 stillborn; score 100% (6/6)
1 function(s) mutated: 6 killed, 0 survived; mutation score 100%
```

The [agent-bug showcase](https://github.com/fastc-lang/fastC/tree/main/examples/showcase/agent-bug#7-is-the-spec-strong-enough) runs the same check on a proven packet parser: its contract allowed a body that drops every payload.

## Mutation operators

Each operator is applied at every site in the function's body, one site per mutant. The set is fixed and the mutants are numbered in source order (`add#1`, `add#2`, ...), so the same source always gives the same mutants.

| Operator | Change |
|---|---|
| `flip-comparison` | `<` to `<=`, `<=` to `<`, `>` to `>=`, `>=` to `>`, `==` to `!=`, `!=` to `==` |
| `constant` | An integer literal `n` to `n + 1`, and to `n - 1` |
| `swap-add-sub` | `+` to `-`, `-` to `+` |
| `replace-operand` | A parameter used as an operand, to another parameter of the same type |
| `drop-statement` | Remove a statement (not a `let`) |
| `negate-condition` | `if (c)` to `if (!(c))` |
| `return-parameter` | `return e;` to `return p;`, for each parameter `p` of the return type |

Mutations are edits of the source text, so the diff shown is exactly what changed.

## Verdicts

Only functions whose `@ensures` (and the loop `@invariant`s their proofs rely on) are all proven are mutated: a contract that does not verify yet says nothing about which mutants it would catch. Others are listed as `skipped` with the reason (an `@ensures` that is `runtime` because it relates variables a loop changes and the loop has no `@invariant`, for example). A loop is modelled, so its body is mutated like any other code. Specifications are never mutated: `@invariant`, `@assert` and `ghost let` stay as they are (dropping a whole loop drops its invariants with it). Each mutant is then compiled, and the function's obligations are proved again:

| Verdict | Meaning | Counted |
|---|---|---|
| `killed` | An obligation of the function that was not disproved before is disproved now: an `@ensures`, a call-site precondition, an `@assert`, a loop invariant (on entry or preserved) or a refinement flow | Yes |
| `survived` | Not killed, every `@ensures` is still proven, and so is every `@assert`, invariant and refinement flow that was proven before: a spec gap | Yes |
| `inconclusive` | Neither: an `@ensures`, or a previously proven assertion or invariant, became `runtime` or `unknown` (the mutant left the modelled subset, an invariant is no longer inductive, or Z3 ran out of budget) | No |
| `stillborn` | The mutant does not compile (a type error, say) | No |

The **mutation score** of a function is `killed / (killed + survived)`. 100% means every mutant the verifier could judge was rejected.

A survivor is not always a bug in the contract. Some mutants are *equivalent*: they compute the same function (`x > y` and `x >= y` choose the same value when both branches return equal results). And some behaviour is deliberately unspecified. Read each survivor's diff and decide; for an agent, a survivor is a question for the user, not a licence to change the contract. For a function that implements a spec (`@implements`), the contract is the spec's: the report says to propose the stronger clause to the spec's owner.

## JSON

`--json` prints one object:

```json
{
  "schema": "fastc.mutate.v1",
  "file": "main.fc",
  "operators": ["flip-comparison", "constant", "swap-add-sub", "replace-operand", "drop-statement", "negate-condition", "return-parameter"],
  "summary": {"functions": 1, "killed": 2, "survived": 4, "inconclusive": 0, "stillborn": 0, "score": 0.3333333333333333},
  "functions": [
    {
      "function": "add",
      "file": "main.fc",
      "ensures": [{"id": "PO-d378e29d7c", "goal": "result >= 0"}],
      "generated": 6, "killed": 2, "survived": 4, "inconclusive": 0, "stillborn": 0,
      "score": 0.3333333333333333,
      "mutants": [
        {"id": "add#2", "operator": "return-parameter", "description": "return `a` instead of `(a + b)`", "line": 7,
         "diff": "@@ -7 +7 @@\n-    return (a + b);\n+    return a;", "outcome": "survived",
         "still_proven": [{"id": "PO-d378e29d7c", "kind": "ensures", "goal": "result >= 0"}]}
      ]
    }
  ],
  "skipped": []
}
```

(abridged; keys are printed in alphabetical order). Each function has the `file` it is in (since 1.6; a module file in a project-wide run), which its mutants' `line` and `diff` refer to. A killed mutant has `killed_by` (each clause with its `counterexample`), an inconclusive one `not_proven` (with each clause's `reason`), and a stillborn one `error`. `score` is `null` when no mutant counts.

## Cost

Each mutant costs one front-end run and the proof of one function, not a whole-program proof. Mutants are proved on `--jobs` threads, and every verdict goes through the [proof caches](prove.md) in `.fastc/cache/` next to the file, so running `fastc mutate` again on unchanged code starts no Z3 process at all. The showcase's `payload_end` (22 mutants) takes about a second.

## In review

*Since 1.4.* Each run records every mutated function's killed and survived counts under `.fastc/cache/mutate/`, keyed by the exact source text (since 1.6, that of the module files the input loads too). [`fastc review`](review.md) shows them in the function's spec-strength line ("mutation: 22 killed, 0 survived"). Any edit to the file makes the record stale, and review then says "mutation: not run on this source". A `--function` run updates only that function's record. `fastc cache clean --proofs` removes the records.

## In CI and for agents

```bash
fastc prove src/main.fc && fastc mutate src/main.fc --fail-on-survivors
```

The MCP server's `mutate` tool (`path`, `function`, `max`) returns the JSON report ([MCP server](mcp.md)).

## Limitations

- Free functions and functions in inline `mod` blocks are mutated (in a project-wide run, those of every module file too); `impl` methods and generic functions are not.
- A function without `@ensures` is not mutated.
- In a loop, a mutant that makes an invariant non-inductive is usually `inconclusive`, not `killed`: Z3's model is a loop state the invariants allow, which may not be reachable, so it is not a counterexample.
- The operator set is small and syntactic. A score of 100% means these mutants are caught, not that the contract is complete.
