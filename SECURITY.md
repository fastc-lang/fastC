# Security Policy

## Supported Versions

| Version | Supported          |
| ------- | ------------------ |
| 1.0.x   | :white_check_mark: |

## What counts as a vulnerability

[THREAT_MODEL.md](THREAT_MODEL.md) defines what fastC guarantees and what it trusts. A proof that holds in `discharge.json` but fails at runtime, a way to construct a capability outside `caps::init`, or a way to run code during a build are all vulnerabilities.

## Reporting a Vulnerability

We take security seriously. If you discover a security vulnerability in FastC, please report it responsibly.

### How to Report

**Do not open a public issue for security vulnerabilities.**

Instead, use **Security → Report a vulnerability** on the affected repository, or email **security@fastc-lang.com**.

Include:
- Description of the vulnerability
- Steps to reproduce
- Potential impact
- Any suggested fixes (optional)

### What to Expect

1. **Acknowledgment**: We will acknowledge receipt within 48 hours
2. **Assessment**: We will assess the vulnerability and its impact
3. **Updates**: We will keep you informed of our progress
4. **Resolution**: We aim to resolve critical issues within 90 days
5. **Credit**: We will credit reporters in our release notes (unless you prefer anonymity)

### Scope

This policy applies to:
- The FastC compiler (`fastc`)
- The FastC language server (`fastc-lsp`)
- The FastC runtime (`runtime/`)
- Generated C code security implications

### Out of Scope

- Vulnerabilities in third-party dependencies (report to their maintainers)
- Issues in user-written FastC code
- Theoretical attacks without proof of concept

## Security Considerations

### Generated C Code

FastC generates C11 code. While FastC provides safety guarantees in safe code:

- `unsafe` blocks can introduce vulnerabilities
- The generated C inherits the security properties of your C compiler
- Always use compiler hardening flags in production (`-fstack-protector`, etc.)

### Compiler Security

The FastC compiler:
- Does not execute user code during compilation
- May make network requests when resolving Git dependencies declared in `fastc.toml`
- Processes only local files specified by the user

## Best Practices

When using FastC in security-sensitive applications:

1. Minimize `unsafe` code
2. Review generated C code for critical paths
3. Use memory sanitizers during development
4. Keep FastC updated to the latest version
5. Enable compiler security features when building generated C
