# RFC: Incremental builds at scale

- Author(s): fastC maintainers
- Discussion: [#231](https://github.com/fastc-lang/fastC/issues/231) (2.0 scope); [#253](https://github.com/fastc-lang/fastC/issues/253) (LSP module files); [#99](https://github.com/fastc-lang/fastC/issues/99) (realistic compile-time comparison), [#31](https://github.com/fastc-lang/fastC/issues/31) (daemon), [#30](https://github.com/fastc-lang/fastC/issues/30) (10K budgets), [#184](https://github.com/fastc-lang/fastC/issues/184) (`fastc recheck`)
- Status: accepted. Phase 0 merged (#256); phases 1 to 3 implemented; phase 4 in progress: builds from records, and a compiler service prototype (see [Progress](#progress))
- Measurements: [benchmarks/scale/RESULTS.md](../../benchmarks/scale/RESULTS.md)

## Summary

2.0 makes V3 the default for release builds (#50), so proof time becomes build time. This RFC answers "are we capable of incremental builds at scale?" with measurements on generated 10K to 250K-line multi-module projects, and lays out how to get there in five phases, each one pull request with before and after numbers on the same fixtures:

0. **Measure, and remove the quadratic costs** (this RFC's pull request): scale fixtures, the measurement harness, and fixes that keep every verdict identical and make a warm `fastc prove` at 100K 7x faster (16.6 s to 2.3 s) and at 250K 14x.
1. **A query-based front end, per module**, so `fastc check` after an edit re-checks the edited module and the modules whose view of it changed.
2. **Obligation fingerprints**, so an unchanged function's obligations are neither rebuilt nor re-encoded on a warm run.
3. **Per-module C and an object cache**, compiled in parallel, so the C compiler recompiles only what changed.
4. **A persistent compiler service** (#31) for the LSP and agents, which phases 1 to 3 make cheap to keep warm.

It confirms or revises each provisional target of #231 from the measurements.

## Motivation

The measurements are in [RESULTS.md](../../benchmarks/scale/RESULTS.md); this section keeps the parts that decide the design. All numbers are from a 24-thread i9-12950HX shared with other builds (load average 2 to 165 during the runs), minimum of several runs; the 100K before/after numbers are from interleaved runs at low load.

**Before this RFC's pull request** (main at 1.5):

| 100K lines (200 modules), warm caches | before | after phase 0 |
|---|---:|---:|
| `fastc check`, any edit | 3.75 s | 1.32 s |
| `fastc prove`, no-op or one edit | 16.6 s | 2.3 s |
| `fastc prove`, cold | 20.9 s | 3.6 s |
| `fastc build --level V3`, cold (fastC only) | 19.7 s | 3.6 s |
| `fastc build --level V3` after a body edit (fastC only) | 16.6 s | 2.9 s |
| `cc -O0` on the emitted C, any edit (8.0 MB, 229K lines) | 7.6 s | 7.2 s |
| LSP: `didChange` of `main.fc` → diagnostics / → proof | 0.80 s / 20.9 s | 0.76 s / 2.9 s |
| 250K: no-op `fastc prove` / V3 build after a body edit | 114 s / 228 s | 7.9 s / 7.1 s |

What made it slow, from profiles:

- `fastc check` re-parsed and re-checked the whole program, and then did it all again: the misleading-contract lints (#182) ran the full pipeline a second time, syntactic discharge and C generation included.
- A warm `fastc prove` grew quadratically with the number of modules: the function-level proof cache key of each function contained the contracts of *every* function in *every* module with the same name as anything it mentions, its own name included. With 200 modules each defining `g0_area`, every key hashed 200 interfaces; SHA-256 and the formatting of those interfaces were half of a warm run.
- Lowering to C looked up the discharge report with a linear scan per check site, and the JSON report with a linear scan per assumed `@ensures`: both quadratic in program size. `fastc prove` also lowered and emitted the whole C program only to throw it away.
- Every function was proven on one thread; a cold proof of 100K lines runs 10,000 Z3 processes.
- The C compiler is handed one translation unit, whatever changed. A no-op `fastc build --cc` reruns it.
- The LSP checks the file being edited on its own. Checking a module file of a multi-module project reports every reference to another module as unresolved and never proves it; checking `main.fc` re-checks the whole program.

What is left after phase 0, from a single-threaded profile of a warm `fastc prove` at 100K (5.0 s; 12.5 s at 250K, so linear now):

| Share of a warm `fastc prove`, 100K lines, one thread | |
|---|---:|
| Rebuilding each cached function's obligations to overlay the cached verdicts (VC construction, interval analysis) | ~30% |
| Front end (parse, resolve, typecheck, mono, policy passes) | ~20% |
| Proof cache keys (canonical text, type fingerprints, SHA-256) and record lookups | ~9% |
| Misleading-contract lints (encode, hash and look up every lint query) | ~5% |
| VIR lowering, per-function bookkeeping, entry-check planning, report assembly | the rest |

With 16 threads the per-function part shrinks and the sequential front end sets the floor: 1.3 s of the 2.3 s. For `fastc check`: typecheck ~40% (expression type recording, escape and move analysis), mono ~15%, the whole-program policy passes (`noalloc_check`, `annotation_check`, `module_graph`, `cap_check`) ~15%, module loading and parsing ~10%, resolve ~10%, desugar and refinement preparation ~8%, linear in program size (1.7 s at 100K, 3.1 s at 250K in-process). No single pass dominates: getting `fastc check` from 1.3 s to 100 ms at 100K needs not re-running the front end on unchanged modules, not a faster pass.

## Design

### Phase 0: measurements and the quadratic fixes (this pull request)

- `fastc bench` fixtures `scale_10k`, `scale_50k`, `scale_100k` and `scale_250k`: one module file per 500 lines, each with a refined type, a struct, a generic struct and function, `Vec` and `HashMap` use, syntactic and Z3-only contracts, a loop with `@invariant`s, a refinement flow, a call into the previous module and an `@implements` binding to `specs/core.fcs`. `_nospec` variants build without a `specs.lock` (the spec gate rightly refuses to build unapproved specs, and a generator must not approve them). `fastc bench --write-fixture NAME [--edit body|contract|reset]` writes and edits them; `benchmarks/scale/run.py` measures; `lsp_latency.py` measures the LSP.
- The proof cache key resolves a qualified callee `a::b::f` to the function verification looks up (`a__b__f`, or any function whose mangled name ends in `__a__b__f`), and ignores the name a `fn` declares. A bare name still matches every function with that name, so the key still over-approximates the call graph. The interface text of each function is computed once per pass, not once per caller.
- Lowering, the JSON report and the text report look up the discharge report through an index by function (`ReportIndex`), so each lookup is proportional to one function's obligations.
- `fastc prove` stops generating C unless the report depends on it (`@panics(never)` needs lowering to find trap sites). `fastc check` runs the front end once and takes the lints from the same run, without generating obligations (the lints do not read them).
- Functions are proven in parallel (`FASTC_PROVE_JOBS`, default the available parallelism up to 16), results merged in program order, so the report is identical whatever the thread count.

### Phase 1: a query-based front end, per module

**Unit.** A module file (and the entry file) is the unit of caching. Finer units (per function) pay off inside a long-lived process and are left to phase 4; across CLI invocations the cost that matters is re-running typecheck and the policy passes over 200 unchanged modules.

**Queries.** For each module `M`:

- `parse(M)`: tokens and AST, keyed by the file's bytes. Parsing all of 100K lines is under 10% of `fastc check`, so this one can stay uncached in the CLI.
- `interface(M)`: everything another module can observe: `pub` item signatures, contracts, struct and enum layouts, refined type predicates, constants' values, `impl` tables, and the `@panics`, `@purity`, `@noalloc` and capability summaries of each function that the whole-program passes need. Fingerprinted canonically (as `fn_to_source` does for the proof cache), so a body edit or a reformat does not change it.
- `check(M)`: resolve, typecheck, `cap_check`, consteval and P10 of `M`'s items, given the interfaces of the modules `M` imports. Its result is the diagnostics plus the per-function type tables. Keyed by `M`'s bytes and the interface fingerprints of its imports (direct imports only: an interface that does not change cannot change what `M` sees through it).
- `summary(M)`: `M`'s contribution to the whole-program passes (`noalloc_check`, `annotation_check`, `module_graph`): its call edges and annotations. The passes then run on summaries, linear in the number of modules, not in lines.
- `mono`: instantiations are keyed by the generic's interface and its type arguments; each instantiation is a query.

An edit to a function body re-runs `parse(M)`, `interface(M)` (same fingerprint), `check(M)` and `summary(M)`, then the summary passes. An edit to a contract changes `interface(M)`, so it re-runs `check` of `M`'s importers too.

**db.rs or salsa.** `crates/fastc/src/db.rs` is a one-query memo table with no dependency tracking. The `salsa` crate gives red-green dependency tracking, cycle handling and fine-grained invalidation, and is what rust-analyzer uses. It also brings crates fastC does not depend on today: `salsa` 0.29 adds 20 with only its `macros` feature (`boxcar`, `crossbeam-queue`, `crossbeam-utils`, `parking_lot`, `rustc-hash`, `thin-vec`, `tracing`, `intrusive-collections`, `hashlink`, `portable-atomic` and their own dependencies) and 26 with its default features (adding `rayon` and `inventory`), measured with `cargo tree` against fastC's 109. It needs Rust 1.95, and its macro-heavy API is what every pass would be rewritten around ([benchmarks/dep-count](../../benchmarks/dep-count/) tracks the dependency budget). The query graph above has five query kinds and one level of dependency (a module's check depends on its imports' interfaces), which `db.rs` can grow to in a few hundred lines with explicit keys. Recommendation: extend `db.rs` for phase 1 and keep the queries' signatures salsa-shaped (pure functions of hashed inputs) so a move to salsa in phase 4, where fine-grained invalidation inside a live process pays off, is mechanical.

**Persistence.** Without a daemon, phase 1 has to persist `check(M)` across processes: its diagnostics and type tables, serialized under `.fastc/cache/queries/check/<key>`. Serializing the full typed AST is not needed: downstream passes (mono, discharge, lowering) re-parse, which is cheap, and read the cached type tables. This requires `Serialize`/`Deserialize` on the type table and diagnostics only, not on every AST node.

**Expected gain**, from the profile: a body edit at 100K re-parses everything (~10% of today's check), re-checks one module of 200 (~0.5% of the ~75% that is per-module), and runs the summary passes (~1%). Roughly 0.2 to 0.3 s for a CLI `fastc check` at 100K, down from 1.3 s, of which about 0.1 s is the fixed cost of every invocation (see phase 4). Under 100 ms needs phase 4.

### Phase 2: obligation fingerprints

The function-level proof cache (#26) already sends only changed functions to Z3. On a hit it still rebuilds the function's obligations without proving them, to overlay the cached statuses: VIR lowering (twice, the second time with callee `@ensures`), VC construction for every call site, safety check and `@ensures`, and interval analysis. That is about 30% of a single-threaded warm `fastc prove` at 100K, plus 5% for the lints, which encode every lint query and look it up in the SMT cache.

The fix stores everything a consumer reads in the function's record: each obligation's id, kind, index, canonical goal text, status, tier, reason, model, suggestion, level, span relative to the function, and the two facts derived from its VC that later passes read (`interval`, used by entry-check removal, and `body_modelled`, used for `assumes`). On a hit the obligations are rebuilt from the record alone; VCs are built only for an obligation that a later pass needs to re-solve (`@panics(never)` models). To make relative spans valid, the key gains the function's exact source text alongside its canonical text, so a reformatted function is re-proven rather than reported at stale positions. Lints get a record of their own under the same key.

The key itself (canonical text, type fingerprints, SHA-256) and the record lookups are about 9% of a warm run. Records are also one JSON file per function (8,800 at 100K). Packing one record file per module, keyed by the module's function keys, cuts the file count by 40x.

Expected gain: a warm `fastc prove` at 100K from 2.3 s to the front end (1.3 s today, 0.2 to 0.3 s after phase 1) plus about 0.3 s, and the contract-edit case to that plus the Z3 time of the edited function and its callers.

### Phase 3: per-module C, an object cache and parallel C compilation

**Emission.** One shared header `fastc_types.h` with every struct, enum and refined-type typedef and every function prototype the program uses, then one `.c` file per fastC module, one for the monomorphized instantiations, and one for the prelude functions the program reaches. Function names are already mangled per module (`m0100__g0_area`), so making them `extern` changes no name. Functions that are `static` today stay `static` within their module's unit when nothing outside it calls them.

**Prelude dead-code elimination** stays whole-program: the reachable set is computed from the call graph before emission (it is cheap), and only the prelude unit depends on it. An edit that adds the first call to a prelude function rebuilds that unit and the caller's, nothing else.

**`#line`** directives are per unit, as today; `--reproducible` keeps basenames. The object cache key includes the unit's text, which contains the `#line` paths, so two checkouts never share an object with the wrong paths.

**Object cache.** Key: SHA-256 of the unit's text, the shared header's text, the runtime header, the compiler's identity (path, `--version`, size) and the flags. Store objects under `.fastc/cache/obj/`. Headers outside the build (`[build] include_dirs`) are covered with the compiler's dependency output (`-MD`): the cache records each object's header list and their hashes, as ccache's direct mode does. The no-op case becomes: emit (or reuse) units, hash them, find every object, relink only if an object changed, and skip the link when the executable's recorded inputs are unchanged.

**Parallelism.** Units compile in parallel (the job count as for proofs). With 200 modules at 100K the C time after a body edit is one unit plus the link.

**Release builds.** Splitting the unit loses cross-module inlining at `-O2`. `--release` keeps a single unit (or uses `-flto` when the compiler supports it) until measurements on #99's realistic program show LTO matches the single unit; `--dev` and the default build use per-module units.

**Expected gain**, measured: `cc -O0` on the single unit takes 7.2 s at 100K and 19 to 28 s at 250K (`-O2`: 28 s and 63 to 162 s); one 500-line module's unit plus the shared header is about 1/200 of the C, so well under a second with the link. At 250K the C compiler is already the largest cost of an edit-build cycle.

### Phase 4: a persistent compiler service (#31)

The LSP is already a long-lived process, and is where phases 1 to 3 should first run in memory: the query database lives in the server, a `didChange` re-runs `parse`/`check`/`summary` of one module and the proof cache lookups of its functions. The same database behind `fastc daemon` (a socket in `.fastc/`) serves `fastc check`, `prove` and `build` for agents, which run them in a loop.

Two things the measurements say about the service:

- The fixed cost of a CLI invocation is about 0.1 s of prelude set-up, checking and monomorphization before any user code: `fastc check` on the 10-line `examples/hello.fc` takes 130 ms (210 ms before phase 0), of which typecheck and mono of the prelude are about 75 ms. A 100 ms `fastc check` target at 100K is not reachable in a fresh process even with every module cached on disk; it needs a warm process, or the prelude's results cached like any other module's.
- The LSP checks one document in isolation. For a module file of a multi-module project it reports a resolve error for every cross-module reference and never proves it (measured: `src/m0100.fc` of `scale_100k` gets `undefined name 'm0099::g0_grow'`), and for the entry file it re-checks the whole program on every change (0.76 s at 100K, then 2.9 s to the proof). Phase 4 checks the project the document belongs to, from the module containing it, with the query database; until then, the LSP should check the project's entry file and filter the diagnostics to the document, a small fix that does not need to wait for phase 4 (#253).

### Progress

**Phase 1** (per-module check; [crates/fastc/src/db/units.rs](../../crates/fastc/src/db/units.rs)) differs from the design above where measurement or soundness argued for it:

- **Interfaces.** A unit's interface is split in two, both fingerprinted from the file's text with the elidable bodies cut out: its *function interface* (each function's attributes, contracts and signature, and the whole text of a generic function) and the *rest* (types, constants, aliases, `impl` and `trait` blocks, `extern` blocks, `use` and `mod` declarations). The function interface is seen only by the units whose paths mention the module (closed over the paths in those units' interfaces, so `pub use` and a signature naming `b::T` count); the rest is part of every unit's key, since types, impls and constants are looked up program-wide, some by bare name (refined struct fields, `impl Drop`). An edit to a body changes neither; an edit to a contract re-checks the modules that may call the function; an edit to a type re-checks everything.
- **Eliding, not re-running per module.** Instead of running the passes per module against stored interfaces, a check whose record hits parses the module file with its function bodies blanked (offsets and lines kept) and every pass skips those functions; declarations and contracts are checked as before. That keeps every whole-program pass as it is, with two kinds of hook: the type checker and the Power of 10 rules skip an elided function, and the call-graph passes (`@noalloc`, `@panics`, `@purity`) and the lints read the function's call edges and lints from the record. No type table is serialized: `fastc check` does not need one. A module holding a closure is never elided (desugaring numbers closures across the program), nor a generic function's body, and only successful checks are recorded, so a failing check's diagnostics are always a clean run's. The safety-critical recursion rule reads every body, so it turns eliding off.
- **The prelude** is a unit like any other (part of phase 1b), keyed by the compiler, so its function bodies are not re-checked either.
- **`mono` per instantiation** (1b) is not done; monomorphization now copies only the signatures of the functions it looks up, not their bodies.
- **The LSP** checks a module file through its project's entry file with the open documents' text (#253), the small fix suggested above for before phase 4, and goes through the same records.
- **Equality** is checked by `benchmarks/scale/equiv.py`, a CI job: after each edit of a scripted sequence on `scale_10k`, `fastc check` and `fastc prove` with warm caches equal a clean run.

Measured ([RESULTS.md](../../benchmarks/scale/RESULTS.md#phase-1-per-module-check)): `fastc check` after a body or contract edit at 100K lines takes 0.31 s instead of 1.5 s (4.7x, load 33 to 55), 0.8 s instead of 3.9 s at 250K; peak memory 172 MB instead of 556 MB at 100K. What is left is checking every module's declarations and contracts and reading 200 files and their records, which the compiler service (phase 4) keeps in memory.

**Phase 2** (obligation records; [crates/fastc/src/discharge/record.rs](../../crates/fastc/src/discharge/record.rs)) goes further than the design above, in two layers:

- **Per function**, as designed: the function-level proof cache now also stores the function's obligations themselves (everything a consumer reads, the condition reduced to the two facts later passes use), under a key that adds where each of its expressions is relative to its start. A hit rebuilds nothing: no lowering for the overlay, no condition, no interval analysis. A moved or reformatted function misses that key and falls back to the old statuses-only record, so it is still not re-proven. A `@panics(never)` function always takes the old path: its trap sites' conditions are asked again for counterexamples.
- **Per module**, on top of phase 1: a proof (`fastc prove`, the language server) elides an unchanged module exactly as a check does, and takes its functions' obligations, lints and the other passes' inputs from the module's record: entry-check planning (its calls and the names it uses as values), the trust surface (its `unsafe` blocks and uses), the allocation and termination passes (#295, #294: its calls as they classify them, its loops, recursive cycle and termination obligations) and monomorphisation (the generic instantiations its bodies ask for). A recorded call whose callee changed kind, or a function whose recursive cycle changed, makes the record not hold, and the proof runs again without records. The front end, lowering and proving of the 199 unchanged modules is skipped, not just their proofs. The record's key adds the solver and the configuration. Whether a caller may assume a callee's `@ensures` depends on the callee's body (#87: it must not assign its parameters), which no interface shows; each record notes that fact for every function of the units it may call, and a proof whose elided module's note no longer holds runs again without records. A proof at V3, or of a program with `@verify(V3)`, `@panics(never)` or `@example`, is proven whole (it reads the generated C: RFC 0014's residual traps, #179, #180), with the function records only; recording each function's contribution to the residual-trap check would lift that. The entry file is elided too, so a single-file program is proven from its record. Packing per module comes with it: one record file per module rather than one per function.

On the way: the assumptions ledger of every `fastc prove` (#183) and entry-check planning (#87) looked the report up with a scan per obligation, quadratic: 6 s and 0.3 s of a warm `fastc prove` at 100K lines. Both use the report index now.

Measured ([RESULTS.md](../../benchmarks/scale/RESULTS.md#phase-2-obligation-records)): a warm `fastc prove` at 100K lines after a body edit takes about 1 to 2.5 s on a machine with load 50 or more (11 to 12 s before, most of it the ledger), with every report byte-identical to a clean run.

**Phase 3** (translation units; [crates/fastc/src/emit/units.rs](../../crates/fastc/src/emit/units.rs), [crates/fastc/src/build_units.rs](../../crates/fastc/src/build_units.rs)) follows the design with these choices:

- **Units by source file**, from one emission: the emitter records each function definition's text while it writes the single file, so the units cost no second emission. A unit holds the definitions lowered from one source file (a monomorphized function goes with its generic, generated glue to a unit of its own); a shared header `<stem>_units.h` has the includes, types, constants, `extern` declarations of the `bytes("...")` buffers and a declaration of every function, and a data unit defines the buffers once. Nothing is renamed. The single file makes every function outside a library's interface `static` (`FC_INTERNAL`, #307); units call each other's, so in the units those are `FC_UNIT_INTERNAL`: external linkage with hidden visibility (ELF and Mach-O), which the link turns local. A library (`src/lib.fc`) is not split, so its C keeps only its interface external; a cross build compiles the single file as well. Every unit's compile and the link pass the single file's floating-point flags (`-ffp-contract=off`, `/fp:precise`, RFC 0020). The runtime header's process-wide state (program arguments, the random generator, Windows' environment and Winsock state) was `static`, one copy per unit: split, `main`'s unit set the arguments and the prelude's unit read its own empty copy. In a split program the header now declares that state `extern` and the data unit defines it. `build/main.c` is still written whole, byte for byte, for the tools and tests that read it.
- **Prelude dead-code elimination stays whole-program** (`prune` runs before the split), so the prelude unit holds the reachable prelude functions; an edit that reaches a new one changes that unit and its caller's.
- **Object cache** under `.fastc/cache/obj/`, keyed by the unit's text, the shared header, the runtime header, the files under `[build] include_dirs` (instead of the compiler's dependency output: one rule for `cc`, `cl` and `clang-cl`), the compiler (resolved path, size, modification time), its arguments and the unit's path (debug information records it, which also keeps two checkouts from sharing an object). Units compile in parallel (`FASTC_CC_JOBS`); the link is skipped when the objects and arguments are those of the executable on disk.
- **`--release` compiles the single file**, as proposed, until LTO is measured against it (#99).
- **Not done: eliding modules in a build.** A build still runs the front end, lowering and emission over every module (with phase 2's function records, the proofs of unchanged functions are not rebuilt). Taking an unchanged module's C from its record needs everything it contributes program-wide (the generic instantiations, `opt`/`res` typedefs, prelude functions and buffers its bodies use) recorded and replayed; that is the remaining gap to the 2 s edit-build target, below.

Measured ([RESULTS.md](../../benchmarks/scale/RESULTS.md#phase-3-translation-units)): at 100K lines a no-op `fastc build --level V3 --cc` takes 0.13 s of CPU instead of 8.3 s (the C compiler no longer reruns), and a build after a body edit 4.9 s of CPU instead of 21 s (one unit of 202 recompiled, then the link). The machine was loaded (70 to 140), so wall times are several times higher; on an idle machine the edit-build cycle is the fastC front end (about 1.3 s), the proofs of the edited function, one unit and the link.

**Phase 4, first part** (builds from records; a compiler service prototype, [crates/fastc/src/daemon.rs](../../crates/fastc/src/daemon.rs)) closes phase 3's gap and starts the service:

- **Builds elide unchanged modules**, at every level, V3 included: a build's module record carries each function's C body as the emitter wrote it, with what every whole-file pass reads of it (prelude pruning, the constants and buffers the emitter keeps, the generated `slice`/`opt`/`res` and function-pointer types), its trap facts (so the residual-trap check of V3 needs no fresh lowering), its buffers, the generic struct and enum instances and the value names its body uses (monomorphization and the entry checks of refined parameters read them), and a fingerprint of what its C depends on beyond its text and the interfaces it sees (its obligations after the program-wide passes, the entry checks its callers prove, whether it can be entered other than by a direct call). A replayed function whose fingerprint changed makes the build run again without records. Temporaries, labels and buffers are numbered per function so a function's C does not depend on the functions before it, and each translation unit declares only what it uses, so a signature edit recompiles the units that define or call the function (2 of 202 at 100K, not all of them) and a new function its own.
- **The quadratic residual-trap check** (RFC 0014's, one scan of every obligation per function with a trap) is fixed: it was 20 s of a build after an edit at 100K on a fixture with many traps.
- **A compiler service prototype**: `fastc daemon` (hidden, Unix, opt-in with `FASTC_DAEMON=1`) serves `fastc build` for one project from a long-lived process, running the client's command line with its working directory, environment and standard streams (passed as descriptors), and keeps what a fresh process reads and decodes before any pass: the records, decoded, and the blanked module files, parsed. Module base offsets come in power-of-two slots, so an edit rarely moves other files' spans and those entries stay valid. It saves about 0.7 s of CPU (0.1 to 0.3 s of wall time) per build at 100K and 180 MB of memory. Not done: routing `check`/`prove`, the language server's query database (the rest of phase 4), finer-grained (per function) queries in memory.

Measured ([RESULTS.md](../../benchmarks/scale/RESULTS.md#phase-4-builds-from-records-and-a-compiler-service)): at 100K lines a `fastc build --level V3 --cc` after a body edit takes 1.7 s instead of 3.7 s (1.5 s through the daemon), after a signature edit or a new function 1.7 to 1.9 s instead of about 6 s (2.2 to 2.3 s of CPU instead of 32 to 36 s), at load 5 to 26; at 1M lines 23 s instead of 59 s (linear but for file writes: 13x the 100K time). The C, report and program equal a clean build's after every edit (`equiv.py`, `tests/build_records.rs`). Profiling at 1M found a second quadratic pass, the no-alias analysis's coverage of struct types (6 s at 1M), also fixed.

### Budgets for 2.0

The provisional targets of #231, revised from the measurements (100K lines, warm caches, CI hardware; the local numbers are on the machine above, and GitHub's runners have been 2 to 3x slower on the 10K budgets):

| Target (#231, provisional) | Measured at 100K after phase 0 (local) | Met by | Proposed for 2.0 |
|---|---|---|---|
| body edit: `fastc check` < 100 ms | 1.38 s (0.31 s after phase 1) | 1 (CLI ~0.2 to 0.3 s), 4 (service) | **revised: < 100 ms through the service and the LSP; < 300 ms for a fresh CLI process**, which pays ~0.1 s of fixed cost before any user code |
| body edit: `fastc build --level V3` < 2 s | 2.85 s fastC + 7.5 s `cc -O0` | 1 + 2 + 3 + 4 | **confirmed, and stated as including the C compiler and link**; met locally after phase 4's builds from records (1.7 s, 1.5 s through the service), not yet on CI hardware |
| contract edit: re-prove the function and its callers, < 3 s | 2.46 s (only those reach Z3 already) | 0 locally; 1 + 2 on CI hardware | **confirmed** |
| no-op rebuild < 200 ms | 0.04 s fastC (project cache hit) + 7.4 s `cc` rerun | 3 (link skip) | **confirmed**, for `fastc build --cc`; needs phase 3's up-to-date check |
| LSP diagnostics after an edit < 300 ms | 0.76 s for `main.fc`; a module file is checked wrongly (0.18 s and 0.20 s after phase 1, #253 fixed) | 4 | **confirmed, and extended: diagnostics < 300 ms for any file of the project, and the background proof < 2 s** (2.9 s today) |
| cold build linear: 250K < 2.5x 100K | fastC cold build 3.85 s → 8.6 s (2.2x); `cc -O0` 7.5 s → 18.8 s (2.5x) | 0 | **confirmed for fastC; add `-O2` (2.2 to 5.2x, noisy) once phase 3 splits the unit** |
| verdicts identical to a clean build | identical (checked, see RESULTS.md) | every phase | **keep, enforced by a CI job comparing incremental and clean reports after each edit kind on `scale_10k`** |
| (new) peak memory | 714 MB at 100K, 1.7 GB at 250K | 1 | **< 512 MB at 100K** (`peak_rss_100k`): about 7 KB per line today, mostly ASTs and type tables kept for the whole program |

Each phase adds its fixture budgets to `compile-time-budget.toml` warn-only with the measured numbers, and phase 4 turns the 100K budgets into enforced gates.

### Implementation plan

One pull request per phase, each measured with `benchmarks/scale/` before and after on the same machine (interleaved, `ab.py`) and on CI through the budgets, and each with the incremental-equals-clean check of its outputs:

| PR | Scope | Budgets it adds or tightens | Expected at 100K (local) |
|---|---|---|---|
| Phase 0 (this one) | Fixtures and harness; proof-cache key, report index, no C for `prove`, one front-end run per `check`, parallel proofs | `incremental_check_100k`, `incremental_prove_100k`, `peak_rss_100k` (warn-only) | done: `prove` 16.6 → 2.3 s, `check` 3.75 → 1.32 s |
| Phase 1a | `interface(M)` and `check(M)` queries in `db.rs`, persisted; whole-program passes on summaries | `incremental_check_100k` to 300 ms (warn-only) | `check` after a body edit 1.3 → ~0.3 s |
| Phase 1b | `mono` per instantiation; prelude results cached like a module | process fixed cost 0.1 → ~0.03 s | `check` ~0.2 s |
| Phase 2 | Obligation records with everything consumers read; lint records; packed per-module record files | `incremental_prove_100k` to 1 s (warn-only) | `prove` after an edit 2.3 → ~0.6 s with phase 1 |
| Phase 3 | Per-module C units, shared header, object cache with dependency files, parallel `cc`, link skip | new `incremental_build_100k` (body edit, `--cc`) < 2 s; `noop_build_100k` < 200 ms | V3 build after a body edit 2.9 + 7.5 → < 2 s total |
| Phase 4 | Query database in the LSP, then `fastc daemon`; the LSP checks module files in their project | new `lsp_edit_100k` < 300 ms; the 100K budgets become enforced | `check` through the service < 100 ms |

Phases 1 and 2 are independent and can land in either order; phase 3 needs neither; phase 4 needs phase 1.

## Verification and soundness

Caching is only allowed to change how fast a verdict is reached, never the verdict. Every phase follows three rules:

1. **A key contains every verdict-affecting input.** For the proof cache that is the function's canonical text and types, the interfaces of every function it may call (over-approximated), the refinements and constants it reads, the solver identity and limits, and the verification level. Phase 0 narrows "may call" from "any function with a name it mentions" to "the function each qualified path resolves to, or any function a bare name could mean": a qualified path in the resolved program is the canonical path verification itself looks up (`a::b::f` is `a__b__f`), so a function outside that set cannot change the verdict. The new tests edit one module's contract and check that the other module's same-named functions stay cached while every caller of the edited function, in its own module, another module and the root, is re-proven and reported as an uncached run would.
2. **Parallel results are merged in program order**, and each function's proof reads only shared, immutable state (the program, its types, the callee table), so the report is byte-identical to a sequential run. Per-thread state is folded back into the calling thread (cache and Z3 counters), or the work stays on it: while a proof bundle is recorded (#184), whose recorder and function-cache bypass are per thread, functions are proven sequentially; a test checks that every SMT-proven obligation of a 24-function program has its query in the bundle. The caches written concurrently are content-addressed files written with a unique temporary name and an atomic rename.
3. **Every phase ships with an equality check**: the report (and, for phase 3, the binary's behaviour on the fixture) after each edit kind, incremental against clean. Phase 0's check: `fastc prove --output-format json` byte-identical to the pre-change compiler cold, warm, and after contract and body edits on `scale_10k`, and an incremental run byte-identical to a clean one after each edit; the emitted C of `fastc build --level V3` byte-identical; `fastc check` (text, JSON, exit code) identical on the 243 `.fc` files under `examples/` and `crates/fastc/tests/`, and `fastc prove` (text and JSON) on 191 examples and adversarial cases.

No runtime check is removed by caching: the lowering pass still removes a check only for a proven obligation, and a cached proven verdict is only returned for an unchanged key.

## Fit with DIRECTION.md

Fast feedback is what makes proving the default bearable: an agent that runs `fastc build` dozens of times a minute must not wait on the 99% of the program it did not touch. The design keeps the compiler a pure function of its inputs (every cache is an optimization that can be deleted) and adds no language surface.

## Compatibility

No language or CLI change in phase 0, except `FASTC_PROVE_JOBS` and the hidden `fastc bench --write-fixture`. The proof cache format version is bumped (`fastc-fn-proof-v7`), so old records are ignored and pruned by `fastc cache clean`. Phase 3 changes the layout of `build/` (several `.c` files) for `--dev` builds; tools that read `build/main.c` keep working for `--release`.

## Cost

Phase 0 adds no dependency. Phase 1 adds serialization of type tables and diagnostics (serde is already a dependency) and a few hundred lines in `db.rs`. Phase 3 adds dependency-file parsing for the object cache. Peak memory of `fastc prove` rises with parallel proofs (573 MB to 693 MB at 100K; 97 MB to 113 MB on the 10K budget fixture, under its 128 MB budget); the per-module front end in phase 1 should bring it back down, since unchanged modules' type tables need not all be live at once.

## Alternatives

- **Do nothing but parallelize.** Parallel proofs and the quadratic fixes make the warm and cold `fastc prove` several times faster, but the front end and the C compiler stay linear in the whole program, so a body edit at 250K still costs seconds before any proof.
- **Salsa from the start.** Discussed in phase 1: the right tool for an in-memory, fine-grained database, more than the CLI needs, at a real dependency cost.
- **Cache the whole typed AST on disk.** Needs serialization of every AST node, and saves at most the parse, which is about 10% of `fastc check` at 100K; caching per-module results and re-parsing is simpler and close in speed.
- **Unity builds with ccache.** ccache keys on the whole preprocessed unit, so any edit misses; it does not help a single-unit build.

## Unresolved questions

- Whether `check(M)`'s key should use the interfaces of direct imports only (sound if interfaces include everything re-exported) or the transitive closure (simpler to argue, more invalidation).
- The granularity of the object cache for very large modules (split a module's unit past some size?).
- Whether `fastc daemon` should be started implicitly by the CLI (as Gradle's daemon is) or only on request.
