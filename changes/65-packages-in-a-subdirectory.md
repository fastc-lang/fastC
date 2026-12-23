### Added
- A git dependency can be a package in a subdirectory of a repository, for repositories that hold several packages (#65, #100). `fastc add <url> --path packages/json` (alias `--subdir`), or `fastc add <url>#packages/json`, adds the package in that directory; `fastc.toml` records it as `subdir = "packages/json"` and `fastc.lock` records the repository commit (`resolved`), the `subdir` and the SHA-256 of that directory only, so a change elsewhere in the repository does not change the pin and `fastc lock` / `fastc build` still catch any change to the package itself. `fastc build`, `fastc lock`, `fastc sbom` (the directory is the package URL's subpath and part of the SPDX download location) and `fastc caps` use the package directory. A `subdir` must be a relative path inside the repository (no `..`, no absolute path, not a symbolic link that leads out of the checkout) holding a `fastc.toml`, or the dependency is refused.

### Changed (stricter)
- A `git` dependency that also sets `path` is rejected with a pointer to `subdir`; the key used to be ignored silently.
- The default Sigstore certificate identity for fastc-core packages is the `fastc-lang/fastc-core` repository's workflows, where the standard-library packages now live (one per `packages/<name>/` directory), instead of any `fastc-lang/fastc-core-<name>` repository. No package shipped a bundle yet.

### Documentation
- The standard-library packages moved, with their history, from twelve `fastc-lang/fastc-core-<name>` repositories to [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core) (`packages/<name>/`). The README, `fastc-core`, `fastc add`, `fastc lock` and ecosystem pages show the new location and syntax; with fastC 1.5, use a path dependency on a checkout.
