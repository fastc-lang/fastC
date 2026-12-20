# CLI Reference

The `fastc` command-line tool provides everything you need to develop FastC programs.

## Commands Overview

| Command | Description |
|---------|-------------|
| `compile` | Transpile FastC to C |
| `check` | Type-check without generating code (a file, or the current project) |
| `fmt` | Format source code (`--check` for CI and [pre-commit](../getting-started/pre-commit.md)) |
| `new` | Create a new project |
| `init` | Initialize project in existing directory |
| `build` | Build project from fastc.toml |
| `run` | Build, compile, and run |
| `fetch` | Fetch dependencies |
| `sbom` | Software bill of materials, CycloneDX or SPDX ([SBOM & capabilities](sbom-caps.md)) |
| `caps` | Per-package capability report and baseline check ([SBOM & capabilities](sbom-caps.md)) |
| `cache` | Show or clean the build, proof and dependency caches ([Cache](cache.md)) |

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

- [Compile](compile.md) - Transpiling to C
- [Build & Run](build-run.md) - Building and running projects
- [Project Management](project.md) - Creating and configuring projects
