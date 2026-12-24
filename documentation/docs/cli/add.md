# Add Command

The `add` command fetches a dependency from a git URL, inspects its capability
surface, verifies its content hash, and records it in `fastc.toml` plus
`fastc.lock`.

`fastc add` records the Git commit and tree SHA-256, so the next build
already has a pin. If you wrote a branch or tag in `fastc.toml` by hand,
run [`fastc lock`](lock.md) before fetching or building (required since
1.6).

## Usage

```bash
fastc add <NAME> [--index file:///absolute/path/packages.toml] [--name ALIAS] [--yes]
fastc add <URL> [OPTIONS]

fastc search json
fastc add json
```

Since 1.6, an exact [index](search.md) name supplies the
git URL, directory and full commit. Use a URL for `--rev` or `--path`.
Unknown names get spelling suggestions. No online lookup follows a miss.
A name resolves to the package's own manifest name, so `fastc add json`
gives `mod fastc_core_json;`. Use `--name` for an alias.

The confirmation includes tier, status and audit date if recorded.
Even with `--yes`, a mismatch in revision, package metadata, subtree hash
or capabilities stops the add before writing. Fetching Git sources may
require network access. Builds and lock resolution never need the index.

## Arguments

| Argument | Description |
|----------|-------------|
| `<URL>` | Git URL to fetch (e.g. `https://github.com/fastc-lang/fastc-core` or `git@github.com:org/repo`). `<URL>#<dir>` names a package in directory `<dir>` of the repository, like `--path <dir>`. |

## Options

| Option | Description |
|--------|-------------|
| `--path <DIR>` | The package's directory inside the repository, for a repository that holds several packages (alias `--subdir`). See [Packages in a subdirectory](#packages-in-a-subdirectory). |
| `--rev <REV>` | Pin to a specific git commit. If omitted, the resolved HEAD of the default branch is recorded. |
| `--name <NAME>` | Override the dep entry name in `fastc.toml`. Defaults to the dep's own `[package].name` value. The entry name is the module name you import, with `-` read as `_`. |
| `--yes` | Skip the interactive confirmation prompt. Useful for CI and scripted setups; do not use as a default. |
| `-h, --help` | Print help |

## Behavior

`fastc add` runs through a fixed sequence:

1. **Fetch.** Clones the URL into the shared cache under
   `~/Library/Caches/fastc/` (macOS) or `~/.cache/fastc/` (Linux). If a
   `--rev` is supplied, that commit is checked out. Otherwise the resolved
   HEAD is recorded as the rev.
   With `--path <dir>` the package is that directory of the checkout.
2. **Probe the manifest.** The dep itself must ship a `fastc.toml` (in
   the package directory, with `--path`). `fastc
   add` reads the dep's `[package].name` and `[package].version` so the
   recorded entry reflects what the dep calls itself.
3. **Compute the content hash.** Walks the fetched tree (sans `.git/`),
   hashes the contents, and prints the lowercase hex sha256. With
   `--path`, only the package directory is hashed.
4. **Scan the capability surface.** Greps the dep's `.fc` files for
   `ref(Cap*)` and `mref(Cap*)` positions. The set of `Cap*` types it
   references is the capability surface — what the dep can do once you've
   passed it the right tokens. Surface-level scan, not full parsing, so it
   works even on deps with compile errors and errs toward over-warning.
5. **Confirm.** Prints the package metadata, resolved rev, sha256, and
   capabilities, then asks `Add `<name>` to fastc.toml? [y/N]`. High-impact
   capabilities (`CapNetConnect`, `CapProcSpawn`, `CapFsWrite`) trigger an
   extra warning line. If the dep's `[build] link_libs` names C libraries,
   they are listed on a `links:` line: they will be linked into your
   program. An entry that is not a plain library name makes `fastc add`
   refuse. Skipped under `--yes`.
6. **Write `fastc.toml`.** Appends the new entry under `[dependencies]`
   with `git`, `rev`, and `sha256` fields populated (and `subdir`, with
   `--path`).
7. **Update `fastc.lock`.** Runs the equivalent of `fastc lock` so the
   new dep — and every existing dep — ends up anchored against the cached
   tree.

## Adding a Dependency Again

Since fastC 1.6, `fastc add` never writes a second entry for
a dependency that `fastc.toml` already has. It recognizes a dependency by
its source, not by its key: the repository URL (up to a trailing `/`,
and for a remote URL a trailing `.git`) plus the package directory. An
index name, a URL with `--path` and a `<URL>#<dir>` all name the same
source.

- **Same pin.** The entry already has this commit (and sha256):
  `fastc add` prints ``<name>` is already a dependency at this rev and
  sha256. Nothing changed.`` and exits successfully. `fastc.toml` and
  `fastc.lock` are untouched. This holds under another key too, for
  example after an earlier `--name`.
- **Another pin.** It prints each field that changes (`rev: <old> ->
  <new>`, `sha256: ...`, a `tag` or `branch` it removes), asks
  ``Update `<name>` in fastc.toml? [y/N]`` (skipped under `--yes`), and
  re-pins that entry in place, keeping the rest of the file as it was.
  The lock entry is re-resolved.
- **Two versions side by side.** With `--name` naming a new key, a
  different pin of the same source is added as a separate dependency,
  and the existing entry stays. If several entries come from the source
  and none has the package's name, `fastc add` asks you to pick one with
  `--name`.
- **Name taken.** If the key is already used by a dependency from
  another source, `fastc add` refuses and names that source. Choose
  another key with `--name`.

## Worked Example

The fastC standard library packages live in one repository,
[fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core), one
package per directory. Add the SQLite bindings:

```bash
fastc add https://github.com/fastc-lang/fastc-core --path packages/sqlite --rev <commit>
```

Console output (abridged):

```
Adding dependency from https://github.com/fastc-lang/fastc-core (directory packages/sqlite)
  fetched to /home/you/.cache/fastc/deps/__probe/.../packages/sqlite

  package: fastc-core-sqlite 0.2.0
  git:     https://github.com/fastc-lang/fastc-core
  subdir:  packages/sqlite
  rev:     <commit>
  sha256:  <sha256 of packages/sqlite>
  caps:    CapFsRead, CapFsWrite, Caps
  links:   sqlite3

  ⚠ this dependency declares high-impact capabilities. Review its source before approving.
Add `fastc-core-sqlite` to fastc.toml? [y/N] y
Updated /home/you/proj/fastc.toml
Import it with `mod fastc_core_sqlite;`
Locking dependency: fastc-core-sqlite
  sha256: <sha256 of packages/sqlite>
Updated fastc.lock
```

The capability scan is textual, so it also reports `Cap*` names that
appear elsewhere in the package's `.fc` files (`Caps` here comes from
its test programs).

After `fastc add`, the `[dependencies]` table looks like:

```toml
[dependencies]
fastc-core-sqlite = { git = "https://github.com/fastc-lang/fastc-core", subdir = "packages/sqlite", rev = "<commit>", sha256 = "<sha256 of packages/sqlite>" }
```

And `fastc.lock` gains a matching entry:

```toml
[[package]]
name = "fastc-core-sqlite"
version = "0.2.0"
source = "git+https://github.com/fastc-lang/fastc-core?rev=<commit>"
resolved = "<commit>"
subdir = "packages/sqlite"
sha256 = "<sha256 of packages/sqlite>"
```

Import the dependency by its entry name, with `-` read as `_`:

```c
mod fastc_core_sqlite;
use fastc_core_sqlite::Db;
```

fastC 1.3 does not map `-` to `_`; there, pass `--name` with a name
that is a valid identifier (`--name sqlite`, then `mod sqlite;`). A name
that matches a prelude module (`json`, `log`, ...) is a redefinition
error.

## Packages in a subdirectory

A repository can hold several packages, one per directory, as
`fastc-core` does. Name the package's directory with `--path`, or put it
after `#` in the URL; the two forms are the same:

```bash
fastc add https://github.com/fastc-lang/fastc-core --path packages/json
fastc add https://github.com/fastc-lang/fastc-core#packages/json
```

- The directory must be a relative path inside the repository
  (`packages/json`): no leading `/`, no `.` or `..` components, no `\`,
  `#` or `:`. It must contain a `fastc.toml` at the fetched commit, and it
  may not be a symbolic link that leads outside the checkout.
- `fastc.toml` records it as `subdir = "packages/json"` next to `git`
  and `rev`, and `fastc.lock` as `subdir` next to `resolved`. `rev` and
  `resolved` are the repository's commit.
- `sha256` is the hash of that directory only (the same walk as for a
  whole repository, rooted at the directory), so a change to another
  package of the repository does not change it, and
  [`fastc lock`](lock.md) reports a change to this one.
- Each package of a repository is fetched into its own checkout in the
  cache; `fastc build`, `fastc lock`, `fastc sbom` and `fastc caps` use
  the package directory. In the SBOM the directory is the package URL's
  subpath (`...?vcs_url=git+<url>@<commit>#packages/json`) and the SPDX
  download location's (`git+<url>@<commit>#packages/json`).
- Changing a dependency's `subdir` makes it another package: its lock
  entry no longer applies and is replaced on the next `fastc lock`.
- A `git` dependency written with `path = "..."` is rejected: `path` is
  for local path dependencies; write `subdir`.

Subdirectory dependencies are available since 1.6.
fastC 1.5 and earlier have no `--path`. With them, clone
the repository and use a path dependency on the package's directory,
for example `fastc-core-json = { path = "../fastc-core/packages/json" }`.

## Naming a Dep Differently

If two upstreams ship packages with the same `[package].name`, use `--name`:

```bash
fastc add https://github.com/forks/fastc-core-cli --rev v0.2.0-fork --name fastc-core-cli-fork
```

The entry in `fastc.toml` will key on `fastc-core-cli-fork`, leaving the
upstream `fastc-core-cli` slot free.

## Non-Interactive Use

For CI and scripted bootstraps, pass `--yes`:

```bash
fastc add https://github.com/fastc-lang/fastc-core --path packages/cli --rev <commit> --yes
```

The capability summary is still printed to stderr — it's recorded in the CI
log even when no human is at the prompt — but no input is required.

## Refusal Conditions

`fastc add` will refuse to proceed if:

- The current directory (or any ancestor) has no `fastc.toml`.
- The fetched dep has no `fastc.toml` of its own. A dep without a manifest
  can't declare a name, version, or capability surface, so there's nothing
  honest to record.
- The git fetch itself fails (network, auth, bad URL).
- `--path` (or the `#<dir>` part of the URL) is not a relative path
  inside the repository, does not exist at the fetched commit, has no
  `fastc.toml`, or the two forms name different directories.
- The entry name is already a dependency from another source, or
  several entries come from the source and `--name` does not say which
  to update. See [Adding a Dependency Again](#adding-a-dependency-again).

It does **not** refuse on missing sigstore bundles or high-impact
capabilities — those are flagged but ultimately your call. The strict
posture is `fastc build --vendor-strict`, which turns missing integrity
fields into hard errors at build time.

## See Also

- [Lock](lock.md) — re-anchoring and verifying the integrity of every dep.
- [fastc-core](../language/fastc-core.md) — the curated packages: SQLite
  bindings, and thin packages over the prelude modules.
