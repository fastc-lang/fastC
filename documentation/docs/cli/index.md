# CLI Reference

The `fastc` command-line tool provides everything you need to develop FastC programs.

## Commands Overview

Every subcommand of `fastc --help`, the page that documents it, and the
release it first shipped in.

| Command | Description | Page | Since |
|---------|-------------|------|-------|
| `compile` | Transpile one file to C | [Compile](compile.md) | 1.0 |
| `check` | Type-check without generating code (a file, or the current project) | [Compile](compile.md#check-command) | 1.0 |
| `verify` | Check, prove, build, test and run the project | [Verify](agents.md#fastc-verify) | 1.6 |
| `guide` | Read built-in language and workflow help | [Guide](agents.md#fastc-guide) | 1.6 |
| `fmt` | Format source code (`--check` for CI and [pre-commit](../getting-started/pre-commit.md)) | [Compile](compile.md#format-command) | 1.0 |
| `p10-rules` | List the Power of 10 rules enforced at a safety level | [Power of 10](../reference/power-of-10.md) | 1.0 |
| `cert-report` | Compliance certification report | [Cert report](cert-report.md) | 1.0 |
| `new` | Create a new project | [Project Management](project.md) | 1.0 |
| `init` | Initialize a project in the current directory | [Project Management](project.md) | 1.0 |
| `build` | Build the project from `fastc.toml` | [Build & Run](build-run.md) | 1.0 |
| `run` | Build, compile the C and run | [Build & Run](build-run.md) | 1.0 |
| `test` | Build and run the program's tests, each in its own process | [Test](test.md) | 1.5 |
| `target` | List cross-compile targets, check a backend | [Target](target.md) | 1.0 |
| `fetch` | Fetch dependencies without building | [Build & Run](build-run.md) | 1.0 |
| `lock` | Record dependency hashes in `fastc.lock` | [Lock](lock.md) | 1.0 |
| `search` | Search the bundled package index offline | [Search](search.md) | 1.6 |
| `add` | Add a git dependency after showing its capabilities | [Add](add.md) | 1.0 |
| `bench` | Compile-time budget benchmark | [Bench](bench.md) | 1.0 |
| `explain` | JSON summary of every function | [Explain](explain.md) | 1.0 |
| `fix` | Mechanical fixes, then format | [Fix](fix.md) | 1.0 |
| `context` | Signatures only, for AI context windows | [Context](context.md) | 1.0 |
| `diff` | Semantic diff, flags weakened contracts | [Diff](diff.md) | 1.0 |
| `mcp` | MCP server on stdin/stdout | [MCP server](mcp.md) | 1.0 |
| `prove` | Prove contracts; exit 1 on a counterexample | [Prove & obligations](prove.md) | 1.1 |
| `obligations` | List proof obligations | [Prove & obligations](prove.md) | 1.1 |
| `mutate` | Mutation-test contracts | [Mutate](mutate.md) | 1.2 |
| `review` | Reviewer manifest of capabilities and contracts | [Review](review.md) | 1.2 |
| `doc` | Standard library lookup | [Doc](doc.md) | 1.3 |
| `plan` | Work orders for approved spec functions | [Plan](plan.md) | 1.6 |
| `merge-gate` | May this change be merged (spec approvals, protected files, contracts, work orders, tests) | [Merge gate](merge-gate.md) | 2.0 |
| `spec` | Spec files: check, list, approve | [Spec](spec.md) | 1.4 |
| `cache` | Show or clean the build, proof and dependency caches | [Cache](cache.md) | 1.4 |
| `sbom` | Software bill of materials, CycloneDX or SPDX | [SBOM & capabilities](sbom-caps.md) | 1.4 |
| `caps` | Per-package capability report and baseline check | [SBOM & capabilities](sbom-caps.md) | 1.4 |
| `assumptions` | What a verdict rests on, per package, and a baseline check | [Assumptions](assumptions.md) | 1.6 |
| `recheck` | Re-run a proof bundle's SMT queries with no cache | [Proof bundles & recheck](recheck.md) | 1.6 |
| `stack` | Static stack bounds per function (x86-64 Linux `cc` or Windows `clang`) | [Stack](stack.md) | 1.6 |
| `why` | Build provenance of one function, as JSON | [Why](why.md) | 1.6 |
| `report` | Summarize local work-order telemetry | [Telemetry](telemetry.md) | 1.6 |
| `record` | Append one harness-supplied gate attempt to telemetry | [Telemetry](telemetry.md#harnesses-and-mcp-clients) | 1.6 |

The language server is a separate binary, `fastc-lsp`; see
[Language Server](../getting-started/language-server.md).

## Quick Reference

```bash
# Type-check a file
fastc check src/main.fc

# Compile to C (stdout)
fastc compile src/main.fc

# Compile to file
fastc compile src/main.fc -o main.c

# Format code
fastc fmt src/main.fc

# Create new project
fastc new my_project

# Build and run
fastc run

# Run the tests
fastc test
```

## Getting Help

```bash
# General help
fastc --help

# Command-specific help
fastc compile --help
fastc build --help
fastc run --help
```

## Topics

- [Compile](compile.md) - Transpiling to C, `check` and `fmt`
- [Build & Run](build-run.md) - Building and running projects
- [Test](test.md) - Running a program's tests (since 1.5)
- [Project Management](project.md) - Creating and configuring projects
- [Doc](doc.md) - Standard library lookup
