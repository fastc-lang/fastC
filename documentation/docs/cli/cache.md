# Cache Command

!!! note "Since 1.4"
    `fastc cache` and the `[cache]` table are on `main` and ship in 1.4.

fastC keeps several on-disk caches so repeated builds and proofs are fast.
None of them is needed for correctness: deleting an entry only means the
next run recomputes it. `fastc cache` shows how big they are and removes
entries.

## Usage

```bash
fastc cache info [--output-format text|json]
fastc cache clean [--build] [--proofs] [--deps] [--all]
                  [--older-than AGE] [--max-size SIZE] [--dry-run]
                  [--output-format text|json]
```

## The caches

| Name | Scope | Location | Holds |
|------|-------|----------|-------|
| `proofs-smt` | project | `<project>/.fastc/cache/discharge/` | Z3 verdicts, keyed by the SMT query |
| `proofs-fn` | project | `<project>/.fastc/cache/queries/discharge/` | Whole-function proof records |
| `mutate` | project | `<project>/.fastc/cache/mutate/` | The last `fastc mutate` result per source, which `fastc review` shows (since 1.4) |
| `modules` | project | `<project>/.fastc/cache/queries/modules/` | What a successful `fastc check` found in each module file, so the next check can leave out the bodies of unchanged modules (since 1.6 (unreleased), [Checking module by module](compile.md#checking-module-by-module)) |
| `objects` | project | `<project>/.fastc/cache/obj/` | Objects of a dev build's translation units, by content (since 1.6 (unreleased), [Translation units](build-run.md#translation-units-and-the-object-cache)) |
| `units` | project | `<project>/.fastc/cache/queries/units/` | Where each module file's function bodies are and the fingerprints of its interface, by the file's contents (since 1.6 (unreleased)) |
| `build` | user | `<cache>/fastc/build/` | Emitted C for single-file compiles |
| `build-project` | user | `<cache>/fastc/project/` | Emitted C and header for project builds |
| `proofs-smt`, `proofs-fn`, `mutate`, `modules`, `units` | user | `<cache>/fastc/proofs/.fastc/cache/…` | Proofs of files outside any project |
| `deps` | user | `<cache>/fastc/deps/<name>/<hash>/` | Fetched git dependencies |
| `proofs-smt`, `proofs-fn`, `mutate`, `modules`, `units` | shared | `$FASTC_CACHE_DIR/discharge/`, `…/queries/discharge/`, `…/mutate/`, `…/queries/modules/`, `…/queries/units/` | The proof caches of every project, when `FASTC_CACHE_DIR` is set (since 1.6 (unreleased)) |

`<cache>` is the user cache directory: `$XDG_CACHE_HOME` or `~/.cache` on
Linux, `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows. The
project caches are listed when you run the command inside a project.

## `fastc cache info`

```text
$ fastc cache info
Cache          Scope    Kind     Entries       Size  Path
proofs-smt     project  proofs         4      424 B  /work/app/.fastc/cache/discharge
proofs-fn      project  proofs         2    2.3 KiB  /work/app/.fastc/cache/queries/discharge
build          user     build          0        0 B  /home/me/.cache/fastc/build (absent)
build-project  user     build          2   18.4 KiB  /home/me/.cache/fastc/project
...
total                                  8   21.1 KiB

Size caps: project ([cache] max_size in fastc.toml): none; user (FASTC_CACHE_MAX_SIZE): none
```

With `--output-format json` it prints an object with `schema`
(`fastc.cache.v1`), `project_root`, `caches` (each with `name`, `kind`,
`scope`, `path`, `exists`, `entries`, `bytes`, `oldest_mtime`,
`newest_mtime`), `total_entries`, `total_bytes` and `limits`.

## `fastc cache clean`

| Option | Description |
|--------|-------------|
| `--build` | Clean the build caches |
| `--proofs` | Clean the proof caches (project and user). Without `--older-than` or `--max-size`, also the build caches, whose C was built from those proofs (since 1.5) |
| `--deps` | Clean the fetched dependencies (re-fetched on the next build; needs the network) |
| `--all` | All of the above |
| `--older-than AGE` | Only remove entries unused for longer than `AGE`: days (`30`), or `30d`, `12h`, `90m`, `45s` |
| `--max-size SIZE` | Remove least recently used entries until the selected caches together take at most `SIZE` (`500MB`, `2GiB`, `4096`) |
| `--dry-run` | Report what would be removed, remove nothing |

With no selector, `clean` covers the build and proof caches. With neither
`--older-than` nor `--max-size`, it removes every entry of the selected
caches. With both, it applies the age limit first.

Sizes: `KB`, `MB`, `GB` are powers of 1000; `K`, `M`, `G`, `KiB`, `MiB`,
`GiB` powers of 1024.

```bash
fastc cache clean --proofs --older-than 30     # proofs unused for a month
fastc cache clean --max-size 500MB             # keep the build+proof caches under 500 MB
fastc cache clean --all                        # everything, dependencies included
```

### Least recently used

A cache hit refreshes the entry's modification time, so `--older-than` and
`--max-size` evict by last use, not by when the entry was written. Since 1.6
(unreleased) an entry refreshed in the last ten minutes is left alone, so
last use is accurate to ten minutes and a warm run writes nothing (on a
FUSE mount or a network file system every refresh is a write).

## A shared proof cache: `FASTC_CACHE_DIR`

Since 1.6 (unreleased). Copies of one project (git worktrees, agentvfs
forks, CI jobs, agent-harness runs) each keep their own `.fastc/cache` and
re-prove everything. Point them at one directory instead:

```bash
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared"
```

The three proof caches of every project then live in that directory, and a
copy re-proves only the functions it changed. Sharing is safe: the keys are
content addresses (the SMT query, or a function with everything its proof
depends on, the solver and the compiler), so a copy never sees a verdict
for code it doesn't have, and every write is atomic, so copies can prove at
the same time.

Add `FASTC_CACHE_READONLY=1` to make the directory read-mostly: `fastc`
looks there after a miss in the project's own `.fastc/cache`, writes new
results only to the project's own cache, never refreshes the shared
directory's mtimes, and `fastc cache clean` leaves it alone. Use this mode
for writers you don't trust, such as coding agents: warm the directory from
the main branch in a trusted process (CI, or whoever runs the agents), and
let the agents read it.

`fastc cache info` lists the shared directory with scope `shared`. See
[Parallel agents](../guides/parallel-agents.md) for a full setup.

### Keeping the source tree clean: `--cache-dir`

By default the proof caches are in `.fastc/cache` in the project. A build
driven by another build system (Make, CMake, Bazel, Cargo's `build.rs`)
usually must not write into the source tree. `fastc build -o <dir>` writes
the C there, and since 1.6 (unreleased) `--cache-dir <dir>`, accepted by
every subcommand, moves the proof caches too:

```bash
fastc build -o "$OUT/fastc" --cache-dir "$OUT/fastc-cache"
```

`--cache-dir` is `FASTC_CACHE_DIR` for one command and overrides it. With
either, `fastc build -o` writes nothing under the project directory.

## Automatic trimming

Two settings trim the caches at the end of every `fastc build` and
`fastc run`, least recently used first:

- `[cache] max_size` in `fastc.toml` caps the project's proof caches:

    ```toml
    [cache]
    max_size = "200MB"
    ```

- The `FASTC_CACHE_MAX_SIZE` environment variable caps the user-level
  build and proof caches, for example on a CI runner with a persistent
  cache: `FASTC_CACHE_MAX_SIZE=1GB`.

The dependency cache is never trimmed automatically. Without either
setting, nothing is trimmed.

## Running alongside other builds

Cleaning is safe while other `fastc` processes run:

- Every cache write goes to a temporary file that is renamed into place, so
  a reader sees a whole entry or none. `clean` never removes temporary
  files younger than an hour (an hour-old one is left over from a crashed
  process and is removed).
- A project build entry is a `.c` file and a header. `clean` removes the
  `.c` first, so a concurrent build sees a miss rather than C without its
  header, and leaves a header younger than a minute alone when its `.c` is
  still being written.
- On Windows a file that another process has open cannot be removed; such
  entries are kept and counted (`failed` in the JSON).

## Security

Anyone who can write to the proof or build caches can make fastC drop
runtime checks or substitute C (see
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md)).
If a cache directory may have been tampered with, `fastc cache clean --all`
(or deleting the directory) restores a clean state. A shared cache (`FASTC_CACHE_DIR`) is
trusted by every project that uses it: anyone who can write to it can plant
a verdict every copy reads, which is why agents should only read it
(`FASTC_CACHE_READONLY=1`) and the directory should be writable only by the
process that warms it.
