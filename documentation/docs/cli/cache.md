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
| `build` | user | `<cache>/fastc/build/` | Emitted C for single-file compiles |
| `build-project` | user | `<cache>/fastc/project/` | Emitted C and header for project builds |
| `proofs-smt`, `proofs-fn`, `mutate` | user | `<cache>/fastc/proofs/.fastc/cache/…` | Proofs of files outside any project |
| `deps` | user | `<cache>/fastc/deps/<name>/<hash>/` | Fetched git dependencies |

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
`--max-size` evict by last use, not by when the entry was written.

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
(or deleting the directory) restores a clean state.
