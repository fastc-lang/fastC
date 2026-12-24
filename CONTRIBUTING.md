# Contributing to FastC

Thank you for your interest in contributing to FastC! This document provides guidelines and information for contributors.

## Code of Conduct

By participating in this project, you agree to abide by our [Code of Conduct](CODE_OF_CONDUCT.md).

## Contributions are open

**Outside pull requests are welcome now.**

- **Start with an issue labelled [`good first issue`](https://github.com/fastc-lang/fastC/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) or [`contributor-ready`](https://github.com/fastc-lang/fastC/issues?q=is%3Aissue+is%3Aopen+label%3Acontributor-ready).** These are scoped for outside contributors, with the files to change and what "done" means.
- **Claim it by commenting** on the issue before you start, so two people don't do the same work. If you stop, say so in a comment.
- **For larger changes, ask in the issue first.** The core team is landing the verification work, which changes the compiler's foundations, so a quick check avoids conflicting work.
- **Bug reports, confusing errors, documentation gaps and design feedback are welcome too.** Open an issue, comment on `verification` and `research` issues, or start a thread in [Discussions](https://github.com/fastc-lang/fastC/discussions).
- **RFCs are welcome** for language changes (see below).

Security and soundness reports are always welcome, privately: see [SECURITY.md](SECURITY.md).

## Direction and RFCs

Read [DIRECTION.md](DIRECTION.md) before proposing language changes. Changes to syntax, semantics, prelude APIs, CLI or JSON contracts, or defaults need an [RFC](docs/rfcs/). Versioning and compatibility rules are in [VERSIONING.md](VERSIONING.md).

## How to Contribute

### Reporting Bugs

Before submitting a bug report:

1. Check the [existing issues](https://github.com/fastc-lang/fastc/issues) to avoid duplicates
2. Ensure you're using the latest version
3. Collect relevant information (OS, Rust version, FastC version)

When submitting a bug report, include:

- A clear, descriptive title
- Steps to reproduce the issue
- Expected vs actual behavior
- Minimal code example that demonstrates the issue
- Error messages and stack traces

### Suggesting Features

Feature requests are welcome! Please:

1. Check existing issues and discussions first
2. Describe the problem your feature would solve
3. Propose a concrete solution
4. Consider how it affects existing code

### Pull Requests

1. **Fork and clone** the repository
2. **Create a branch** for your changes: `git checkout -b feature/my-feature`
3. **Make your changes** following our coding standards
4. **Add tests** for new functionality
5. **Run the test suite**: `cargo test`
6. **Commit** with clear messages
7. **Push** and create a Pull Request

#### PR Guidelines

- Keep PRs focused on a single change
- Update documentation as needed
- Add tests for new features
- Ensure CI passes
- Respond to review feedback promptly

## Development Setup

### Prerequisites

- Rust 1.85 or later
- Git

### Building

```bash
git clone https://github.com/fastc-lang/fastc.git
cd fastc
cargo build
```

### Running Tests

```bash
# All tests
cargo test

# Specific test
cargo test test_name

# With output
cargo test -- --nocapture
```

Changes to the verifier (`src/vir/`, `src/discharge/`, `src/refine.rs`)
or to how lowering emits checks must also pass a long run of the
differential soundness test, which proves random programs and runs them
with and without the proven checks:

```bash
scripts/soundness.sh          # 2000 programs; needs z3 and a C compiler
```

See [docs/testing.md](docs/testing.md#soundness-testing).

### Project Structure

```
crates/
├── fastc/           # Main compiler
│   ├── src/
│   │   ├── lexer/   # Tokenization
│   │   ├── parser/  # Parsing
│   │   ├── ast/     # AST definitions
│   │   ├── resolve/ # Name resolution
│   │   ├── typecheck/ # Type checking
│   │   ├── lower/   # FastC → C lowering
│   │   └── emit/    # C code emission
│   └── tests/       # Integration tests
└── fastc-lsp/       # Language server
```

## Coding Standards

### Rust Style

- Follow standard Rust formatting (`cargo fmt`)
- Use `cargo clippy` and address warnings
- Write documentation comments for public APIs
- Keep functions focused and reasonably sized

### Commit Messages

Use clear, descriptive commit messages:

```
feat: add support for generic functions

- Implement generic type parameters
- Add type inference for generics
- Update parser for new syntax
```

Prefixes:
- `feat:` - New feature
- `fix:` - Bug fix
- `docs:` - Documentation
- `test:` - Tests
- `refactor:` - Code refactoring
- `chore:` - Maintenance

### Testing

- Write tests for new features
- Include both positive and negative test cases
- Use snapshot tests for compiler output
- Test edge cases and error conditions

## Changelog

Don't edit `CHANGELOG.md` in a pull request. Add one fragment file to [`changes/`](changes/README.md) (`<issue-or-pr-number>-<slug>.md`, with the usual `### Added` / `### Fixed` / ... headings). Fragments are folded into `CHANGELOG.md` at release, so parallel pull requests don't conflict.

## Review Process

1. All PRs require at least one review
2. CI must pass before merging
3. Maintain a clean commit history
4. Squash commits if requested

## Releasing

1. Follow the release checklist in [VERSIONING.md](VERSIONING.md): the `[Unreleased]` section of `CHANGELOG.md` becomes `## [MAJOR.MINOR] - YYYY-MM-DD`.
2. Tag and push: `git tag vMAJOR.MINOR && git push origin vMAJOR.MINOR` (release candidates: `vMAJOR.MINOR-rc.N`).
3. [`.github/workflows/release.yml`](.github/workflows/release.yml) builds, signs and attaches the binaries, and uses that `CHANGELOG.md` section as the release notes. A final release whose section is missing fails before anything is attached; a release candidate falls back to the `[MAJOR.MINOR]` or `[Unreleased]` section.

## Getting Help

- Open an issue for questions
- Check the [documentation](https://docs.fastc-lang.com)
- Review existing issues and PRs for context

## License

By contributing, you agree that your contributions will be licensed under the MIT License.
