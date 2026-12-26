//! Compilation driver - orchestrates the compilation phases

use std::collections::HashMap;
use std::path::Path;

use crate::ast::File;
use crate::deps::{Manifest, ModuleLoader};
use crate::desugar::desugar;
use crate::diag::CompileError;
use crate::diag::files::SourceFiles;
use crate::emit::Emitter;
use crate::lexer::{Lexer, strip_comments};
use crate::lower::Lower;
use crate::mono::monomorphize;
use crate::p10::{P10Checker, P10Config};
use crate::parser::Parser;
use crate::prelude::prelude_items;
use crate::resolve::Resolver;
use crate::timing::time_pass;
use crate::typecheck::TypeChecker;
use crate::verify::{VerifyLevel, VerifyPolicy};

/// Parse FastC source code into an AST (phases 1-2 only)
///
/// This is useful for analysis tools that need the AST without full compilation.
/// Does not perform name resolution or type checking.
pub fn parse(source: &str, filename: &str) -> Result<File, CompileError> {
    // Phase 1: Lex (strip comments for parser)
    let tokens = time_pass("lex", || {
        let lexer = Lexer::new(source);
        strip_comments(lexer.collect())
    });

    // Phase 2: Parse
    let ast = time_pass("parse", || {
        let mut parser = Parser::new(&tokens, source, filename);
        parser.parse_file()
    })?;

    Ok(ast)
}

/// Parse a source file and, when it is inside a project (a
/// `fastc.toml` above it), load every `mod name;` it declares from
/// `src/name.fc`. No prelude, no checking: this is the surface that
/// `fastc explain` / `fastc context` describe.
pub fn parse_with_modules(source: &str, filename: &str) -> Result<File, CompileError> {
    parse_with_files(source, filename).map(|(ast, _)| ast)
}

/// [`parse_with_modules`], with the module, spec and prelude files its
/// spans point into ([`crate::diag::files`]).
pub fn parse_with_files(source: &str, filename: &str) -> Result<(File, SourceFiles), CompileError> {
    let mut ast = parse(source, filename)?;
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    Ok((ast, files))
}

/// The `@implements` bindings of a source file and the modules it loads
/// (#24): which function implements which spec of the project's
/// `specs/*.fcs`. Fails when a binding does (unknown spec, signature
/// mismatch, a strengthened precondition).
pub fn spec_bindings(
    source: &str,
    filename: &str,
) -> Result<Vec<crate::specfile::Binding>, CompileError> {
    let mut ast = parse(source, filename)?;
    load_modules(&mut ast, filename, source, Vec::new()).map(|(_, b)| b)
}

/// The typechecker's expression types for `source`, without compiling
/// it: parse, modules, prelude, desugar, resolve and typecheck, as
/// `compile` runs them. Spans in the table are those of
/// [`parse`]`(source, filename)`. For tools that reason about contracts
/// without building (`fastc diff`'s spec-weakening check).
pub fn type_table(
    source: &str,
    filename: &str,
) -> Result<crate::typecheck::TypeTable, CompileError> {
    let tokens = strip_comments(Lexer::new(source).collect());
    let mut ast = Parser::new(&tokens, source, filename).parse_file()?;
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    let typed = || {
        let ast = desugar(&strip_test_fns(prepend_prelude(ast)));
        let (ast, refinements) = crate::refine::prepare(ast, source)?;
        let (ast, symbols) = Resolver::resolve_and_qualify(source, ast)?;
        let (_, mut typechecker) = typecheck_unit(ast, source, &symbols, &refinements)?;
        Ok(typechecker.take_types())
    };
    typed().map_err(|e: CompileError| e.relocate(&files))
}

/// Type the entry file, including its tests. Only entry-file spans can
/// become edits; the prelude and loaded modules have shifted offsets.
pub(crate) fn unwrap_patterns(
    source: &str,
    filename: &str,
) -> Result<std::collections::HashMap<usize, &'static str>, CompileError> {
    let mut ast = parse(source, filename)?;
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    crate::diag::files::with_files(&files, || {
        let ast = desugar(&prepend_prelude(ast));
        let (ast, refinements) = crate::refine::prepare(ast, source)?;
        let (ast, symbols) = Resolver::resolve_and_qualify(source, ast)?;
        let (_, checker) = typecheck_unit(ast, source, &symbols, &refinements)?;
        Ok(checker.unwrap_patterns)
    })
    .map_err(|e: CompileError| e.relocate(&files))
}

/// The type of each `let x = e;` (and `for (let x = e; ...)`) in
/// `source` that leaves its type out (RFC 0010): `(name, span of the
/// initializer, type)`, in source order. Empty when the file uses no such
/// binding; an error when it does not type-check. For editor hovers.
pub fn inferred_lets(
    source: &str,
    filename: &str,
) -> Result<Vec<(String, crate::lexer::Span, crate::ast::TypeExpr)>, CompileError> {
    let tokens = strip_comments(Lexer::new(source).collect());
    let mut ast = Parser::new(&tokens, source, filename).parse_file()?;
    let mut wanted = Vec::new();
    crate::elaborate::inferred_lets(&ast, &mut wanted);
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    let typed = || {
        let ast = desugar(&strip_test_fns(prepend_prelude(ast)));
        let (ast, refinements) = crate::refine::prepare(ast, source)?;
        let (ast, symbols) = Resolver::resolve_and_qualify(source, ast)?;
        let mut typechecker = TypeChecker::new(source, symbols);
        typechecker.set_refinements(&refinements);
        typechecker.check(&ast)?;
        Ok(typechecker.take_elaborations())
    };
    let elab = crate::diag::files::with_files(&files, typed)
        .map_err(|e: CompileError| e.relocate(&files))?;
    Ok(wanted
        .into_iter()
        .filter_map(|(name, span)| {
            let ty = elab.lets.get(&span)?.clone();
            Some((name, span, ty))
        })
        .collect())
}

// Keep discharge, VIR evaluation and Pancake lowering on the same types.
// Use mono's substitution, never infer types from a mangled name. Missing
// and ambiguous expression entries stay unknown.
fn specialise_user_types(
    types: &mut crate::typecheck::TypeTable,
    instances: &[crate::mono::Instance],
    prelude: &(
        std::collections::HashSet<String>,
        std::collections::HashSet<String>,
    ),
) {
    for (mangled, generic, subst) in instances {
        // Keep the typed return-length contracts of the verified copy
        // operations available to callers outside prelude proof runs.
        let copy = matches!(
            generic.as_str(),
            "vec__clone" | "vec__concat" | "vec__from_slice" | "vec__copy_range"
        );
        if (copy || !crate::prelude::is_prelude_fn(&prelude.0, &prelude.1, mangled))
            && subst.values().all(|ty| match ty {
                crate::ast::TypeExpr::Primitive(_) => true,
                // Use the checker's type identity and pointer metadata.
                // Compound substitutions still need separate modelling.
                crate::ast::TypeExpr::Named(name) => !types.holds_rawm(name),
                _ => false,
            })
            && types.function(mangled).is_none()
        {
            types.specialise(mangled, generic, subst);
        }
    }
}

/// The user functions of `source` in the verification IR, as discharge
/// proves them at `level` (#187): parse, modules, prelude, desugar,
/// refinements, resolve, typecheck and monomorphization as `compile`
/// runs them, then lowering to VIR with the callee `@ensures` each call
/// may assume. For the VIR reference evaluator ([`crate::vir::eval`]).
/// After them come the prelude functions they call whose `@requires` the
/// C checks on entry, as [`crate::vir::eval::contract_stub`]s, so that the
/// evaluator checks those preconditions too.
pub fn vir_program(
    source: &str,
    filename: &str,
    level: VerifyLevel,
) -> Result<Vec<crate::vir::Function>, CompileError> {
    let tokens = strip_comments(Lexer::new(source).collect());
    let mut ast = Parser::new(&tokens, source, filename).parse_file()?;
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    let lowered = || {
        let prelude = prelude_items();
        let names = (
            crate::prelude::fn_names(&prelude),
            crate::prelude::generic_fn_names(&prelude),
        );
        let ast = desugar(&prepend_items(prelude, ast));
        let (ast, mut refinements) = crate::refine::prepare(ast, source)?;
        let (ast, symbols) = Resolver::resolve_and_qualify(source, ast)?;
        let (ast, mut typechecker) = typecheck_unit(ast, source, &symbols, &refinements)?;
        refinements.add_flows(typechecker.take_refine_flows());
        let mut types = typechecker.take_types();
        let ast = strip_test_fns(ast);
        refinements.attach(&ast);
        let (mono, instances) = crate::mono::monomorphize_with_instances(&ast, &symbols, source)?;
        specialise_user_types(&mut types, &instances, &names);
        crate::mono::remap_types(&mut types, &ast, &mono);
        Ok(crate::discharge::vir_functions(
            &mono,
            Some(&types),
            Some(&refinements),
            level,
            &|name| crate::prelude::is_prelude_fn(&names.0, &names.1, name),
            true,
        ))
    };
    crate::diag::files::with_files(&files, lowered).map_err(|e: CompileError| e.relocate(&files))
}

/// Compile `source` with the Pancake backend (since 1.6, #234): the
/// user functions `main` reaches, lowered from VIR to Pancake, with the
/// C side of the FFI boundary. `level` is the build's verification level
/// (a function's `@verify` raises it). A program outside the fragment is a
/// [`CompileError::Backend`] naming the construct. Run the C pipeline
/// first for the program's ordinary diagnostics: this only lowers.
pub fn compile_pancake(
    source: &str,
    filename: &str,
    level: VerifyLevel,
) -> Result<crate::pancake::Output, CompileError> {
    let tokens = strip_comments(Lexer::new(source).collect());
    let mut ast = Parser::new(&tokens, source, filename).parse_file()?;
    let (files, _) = load_modules(&mut ast, filename, source, Vec::new())?;
    let lowered = || {
        let prelude = prelude_items();
        let names = (
            crate::prelude::fn_names(&prelude),
            crate::prelude::generic_fn_names(&prelude),
        );
        let ast = desugar(&prepend_items(prelude, ast));
        let (ast, mut refinements) = crate::refine::prepare(ast, source)?;
        let (ast, symbols) = Resolver::resolve_and_qualify(source, ast)?;
        let (ast, mut typechecker) = typecheck_unit(ast, source, &symbols, &refinements)?;
        refinements.add_flows(typechecker.take_refine_flows());
        let mut types = typechecker.take_types();
        let ast = strip_test_fns(ast);
        refinements.attach(&ast);
        let (mono, instances) = crate::mono::monomorphize_with_instances(&ast, &symbols, source)?;
        specialise_user_types(&mut types, &instances, &names);
        crate::mono::remap_types(&mut types, &ast, &mono);
        let is_prelude = |name: &str| crate::prelude::is_prelude_fn(&names.0, &names.1, name);
        let vir = crate::discharge::vir_functions(
            &mono,
            Some(&types),
            Some(&refinements),
            level,
            &is_prelude,
            false,
        );
        let decls: std::collections::HashMap<String, &crate::ast::FnDecl> =
            crate::pancake::fn_decls(&mono.items)
                .into_iter()
                .filter(|(n, _)| !is_prelude(n))
                .collect();
        let mut inputs = std::collections::HashMap::new();
        let mut order = Vec::new();
        for f in &vir {
            let Some(decl) = decls.get(&f.name) else {
                continue;
            };
            let fn_level = decl.verify.map_or(level, |v| v.max(level));
            order.push(f.name.clone());
            inputs.insert(
                f.name.clone(),
                crate::pancake::Input {
                    decl,
                    vir: f,
                    level: fn_level,
                },
            );
        }
        crate::pancake::lower(&inputs, &order).map_err(|u| {
            let span = u.span.clone().unwrap_or(0..0);
            CompileError::backend(
                u.to_string(),
                span,
                source,
                "the Pancake backend compiles the verified core: integers and bool, \
                 control flow, calls and contracts (docs/backends.md); build this \
                 program with the C backend",
            )
        })
    };
    crate::diag::files::with_files(&files, lowered).map_err(|e: CompileError| e.relocate(&files))
}

/// Type-check a resolved compilation unit. The body shorthand of RFC 0010
/// (`let x = e;`, literals typed by their context) is elaborated into the
/// long form and the result checked again, so every later pass sees what
/// the long form produces (see [`crate::elaborate`]). Returns the checked
/// tree and the checker that accepted it. A unit without such shorthand is
/// checked once and returned unchanged.
fn typecheck_unit<'s>(
    mut ast: File,
    source: &'s str,
    symbols: &crate::resolve::SymbolTable,
    refinements: &crate::refine::Refinements,
) -> Result<(File, TypeChecker<'s>), CompileError> {
    // The second run records nothing: the long form has no shorthand
    // left. The bound only guards against a checker bug.
    for _ in 0..3 {
        let mut typechecker = TypeChecker::new(source, symbols.clone());
        typechecker.set_refinements(refinements);
        typechecker.check(&ast)?;
        let elab = typechecker.take_elaborations();
        if elab.is_empty() {
            // `untrusted(T)` is a compile-time discipline (RFC 0025): once
            // the program is accepted, every later pass sees `T`.
            crate::untrusted::erase_file(&mut ast);
            return Ok((ast, typechecker));
        }
        crate::elaborate::apply(&mut ast, &elab);
    }
    Err(CompileError::type_error(
        "internal error: the body shorthand did not elaborate (please report this)",
        0..0,
        source,
    ))
}

/// Type-check FastC source without emitting C
///
/// Runs phases 1-4 plus Power of 10 checking with standard config.
/// Returns `Ok(())` if the source is valid, or an error otherwise.
pub fn check(source: &str, filename: &str) -> Result<(), CompileError> {
    check_with_p10(source, filename, P10Config::standard())
}

/// Type-check FastC source with Power of 10 rule enforcement
///
/// Runs phases 1-4 plus Power of 10 checking.
/// Returns `Ok(())` if the source is valid, or an error otherwise.
pub fn check_with_p10(
    source: &str,
    filename: &str,
    p10_config: P10Config,
) -> Result<(), CompileError> {
    check_with_files(source, filename, p10_config).0
}

/// [`check_with_p10`], also returning the module and prelude files the
/// check loaded (`None` when loading them failed): where each module
/// file's spans start, for mapping a span back to its file.
pub fn check_with_files(
    source: &str,
    filename: &str,
    p10_config: P10Config,
) -> (Result<(), CompileError>, Option<SourceFiles>) {
    let mut files = None;
    let result = match check_loading(source, filename, p10_config.clone(), &mut files, false) {
        Err(Retry::Decode) => check_loading(source, filename, p10_config, &mut files, true),
        other => other,
    };
    (result.map_err(Retry::into_error), files)
}

/// Why a per-module check stopped: an error to report, or a record that
/// did not decode (or a plan that elided what it must not), after which
/// the check runs again eliding nothing.
enum Retry {
    Error(CompileError),
    Decode,
}

impl From<CompileError> for Retry {
    fn from(e: CompileError) -> Self {
        Retry::Error(e)
    }
}

impl Retry {
    fn into_error(self) -> CompileError {
        match self {
            Retry::Error(e) => e,
            Retry::Decode => unreachable!("a check that elides nothing decodes no record"),
        }
    }
}

fn check_loading(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    loaded: &mut Option<SourceFiles>,
    no_hits: bool,
) -> Result<(), Retry> {
    let tokens = time_pass("lex", || {
        let lexer = Lexer::new(source);
        strip_comments(lexer.collect())
    });

    let (mut ast, closures) = time_pass("parse", || {
        let mut parser = Parser::new(&tokens, source, filename);
        parser.parse_file().map(|f| (f, parser.closures()))
    })?;

    let mut session = check_session(
        filename,
        format!("check {:?}", p10_config),
        false,
        &p10_config,
    )
    .map(|s| if no_hits { s.without_hits() } else { s });
    if let Some(s) = session.as_mut() {
        s.add_unit(
            filename,
            Vec::new(),
            0,
            source,
            None,
            &tokens,
            &ast,
            closures,
        );
    }
    let (files, _) = load_modules_in(&mut ast, filename, source, Vec::new(), &mut session)?;
    *loaded = Some(files.clone());
    let elision =
        plan_elision(session.as_ref(), source.len(), &files).map_err(|()| Retry::Decode)?;
    let result = crate::db::units::with_elision(elision.clone(), || {
        crate::diag::files::with_files(&files, || check_loaded(ast, source, p10_config))
    })
    .map_err(|e| e.relocate(&files));
    if result.is_ok()
        && let (Some(s), Some(e)) = (&session, &elision)
    {
        s.store_records(e);
    }
    Ok(result?)
}

/// A per-module check of `filename` (RFC 0015 phase 1,
/// [`crate::db::units`]): when it is in a project, the module files whose
/// check is recorded under the same inputs are checked from their
/// interfaces. `mode` names the check's configuration. Off with
/// `FASTC_INCREMENTAL=0`, and under the safety-critical Power of 10 rules
/// unless recursion is allowed (the recursion rule reads every body).
fn check_session(
    filename: &str,
    mode: String,
    prove: bool,
    p10_config: &P10Config,
) -> Option<crate::db::units::Session> {
    if !crate::db::units::enabled() {
        return None;
    }
    if p10_config.level == crate::p10::SafetyLevel::SafetyCritical && !p10_config.allow_recursion {
        return None;
    }
    let root = find_project_root(Path::new(filename))?;
    Some(crate::db::units::Session::new(&root, mode, prove))
}

/// Look up the check of every unit `session` loaded, and parse the
/// blanked units that missed again whole. Runs right after the module
/// files are loaded, before anything (spec binding) changes their items.
fn plan_units(ast: &mut File, session: &mut crate::db::units::Session) -> Result<(), CompileError> {
    time_pass("query_prelude", || session.add_prelude());
    let hits = time_pass("query_plan", || session.plan());
    for (u, hit) in session.units.iter().zip(&hits) {
        let name = if u.prelude {
            crate::diag::files::PRELUDE_FILE.to_string()
        } else if u.modpath.is_empty() {
            "<entry>".to_string()
        } else {
            u.modpath.join("::")
        };
        let query = match (session.builds(), session.proving()) {
            (true, _) => "build",
            (false, true) => "prove",
            (false, false) => "check",
        };
        crate::timing::record_query(format!("{}({})", query, name), *hit);
    }
    for (u, hit) in session.units.iter().zip(&hits) {
        if u.blanked && !hit {
            let (file, _) = crate::deps::parse_at(&u.text, &u.path, u.base)?;
            crate::db::units::splice(&mut ast.items, &u.modpath, file.items);
        }
    }
    // The entry file was parsed whole before the session existed: when it
    // is elided, parse it again blanked.
    if let (Some(root), Some(true)) = (session.units.first(), hits.first()) {
        let text = crate::db::units::blank(&root.text, &root.info);
        let (file, _) = crate::deps::parse_at(&text, &root.path, 0)?;
        crate::db::units::replace_root(&mut ast.items, file.items);
    }
    Ok(())
}

/// The elision to check with, once every file is loaded (`files`, and the
/// entry file of `entry_len` bytes). `Err(())` when a record does not
/// decode: check again with a session that elides nothing.
fn plan_elision(
    session: Option<&crate::db::units::Session>,
    entry_len: usize,
    files: &SourceFiles,
) -> Result<Option<std::rc::Rc<crate::db::units::Elision>>, ()> {
    let Some(session) = session else {
        return Ok(None);
    };
    let mut all_files = files.clone();
    all_files.add_prelude();
    let files = crate::discharge::record::Files::new(entry_len, &all_files);
    time_pass("query_load", || session.elision(files))
        .map(|e| Some(std::rc::Rc::new(e)))
        .ok_or(())
}

/// [`check_with_p10`] plus the misleading-contract lints that need no
/// solver (#182, [`crate::prove::syntactic_lints`]), from one run of the
/// front end: `fastc check` used to run it twice, once to check and once
/// for the lints (#231). Fails exactly when [`check_with_p10`] does, with
/// the same error: the passes that can fail run in the same order, and
/// what this adds (recording refinement flows and the lints) cannot
/// fail. No obligations are generated: the lints do not read them.
pub fn check_with_lints(
    source: &str,
    filename: &str,
    p10_config: P10Config,
) -> Result<Vec<crate::discharge::Lint>, CompileError> {
    let cfg = crate::discharge::DischargeConfig {
        enable: false,
        syntactic: true,
        ..Default::default()
    };
    let policy = VerifyPolicy::at(VerifyLevel::V1);
    let (_, report, _, _) = analyze_for(
        source,
        filename,
        p10_config,
        &cfg,
        &policy,
        Vec::new(),
        &|_| true,
        false,
        false,
        true,
        false,
    )?;
    Ok(report.lints)
}

/// [`check_with_p10`] after parsing and module loading.
fn check_loaded(ast: File, source: &str, p10_config: P10Config) -> Result<(), CompileError> {
    // Inject the built-in prelude (Eq/Ord/Copy traits + primitive impls)
    // before any further pass — these declarations become part of the
    // user's compilation unit. See `crate::prelude`.
    let ast = time_pass("prelude", || prepend_prelude(ast));

    // Lift impl blocks' methods to free `Type_method` functions. The
    // original `Item::Impl` and `Item::Trait` items remain so resolve,
    // typecheck, and mono can read the trait-impl table.
    let ast = time_pass("desugar", || desugar(&ast));
    let (ast, refinements) = crate::refine::prepare(ast, source)?;

    // Resolve, and rewrite every reference to a module item to the
    // canonical path the resolver bound it to, so typecheck, mono and
    // lowering never re-resolve a bare name against a different module
    // (issues #114, #118, #124).
    let (ast, symbols) = time_pass("resolve", || Resolver::resolve_and_qualify(source, ast))?;

    let (ast, _) = time_pass("typecheck", || {
        typecheck_unit(ast, source, &symbols, &refinements)
    })?;
    // Same policy passes as `fastc compile`, so `fastc check` never
    // reports "No errors found." for a file that then fails to build.
    // Test functions are checked like any other function (#190), then
    // removed: nothing after this point sees them.
    semantic_checks(&ast, source, p10_config)?;
    let ast = strip_test_fns(ast);
    time_pass("mono", || monomorphize(&ast, &symbols, source))?;

    Ok(())
}

/// The policy passes that run after type checking: capability rules,
/// `@noalloc`, v1.3 annotations, module headers and Power of 10.
/// Shared by `check` and the compile pipeline so both report the
/// same errors.
fn semantic_checks(ast: &File, source: &str, p10_config: P10Config) -> Result<(), CompileError> {
    // Capability lint: prevents fabricating sealed `Cap*` values
    // outside `mod caps`. Runs after typecheck so we already know
    // every struct literal is well-typed; this pass only adds the
    // policy check.
    time_pass("cap_check", || crate::cap_check::check_caps(ast, source))?;

    // `const` initializers are evaluated with the body's rules; one that
    // would trap (signed overflow, a zero divisor, a shift count out of
    // range) is rejected (#163).
    time_pass("consteval", || crate::consteval::check_file(ast, source))?;

    // @noalloc enforcement: walks every fn marked `@noalloc` and
    // fails if its transitive call set reaches the heap allocator.
    time_pass("noalloc_check", || {
        crate::noalloc_check::check_noalloc(ast, source)
    })?;

    // v1.3 annotation enforcement: `@panics(never)` and
    // `@purity(pure)` against the transitive call set.
    time_pass("annotation_check", || {
        crate::annotation_check::check_annotations(ast, source)
    })?;

    // `become` (RFC 0024): a guaranteed tail call must be one C can make.
    time_pass("tailcall", || crate::tailcall::check(ast, source))?;

    // v1.3 module-graph validation: `//! @module / @owns / @arch /
    // @depends / @threading / @invariants` headers. A `mod` block
    // without a header parses untouched; one with a header must
    // declare every required key. Strict mode (a header on every
    // inline module) is checked in `load_modules`, before the prelude.
    time_pass("module_graph", || {
        crate::module_graph::validate(ast, source)
    })?;

    // Calls in specifications (RFC 0023): only to pure functions that
    // read their arguments and terminate.
    time_pass("spec_calls", || crate::spec_calls::check(ast, source))?;

    time_pass("p10", || {
        let p10_checker = P10Checker::new(p10_config);
        p10_checker.check_and_report(ast, source)
    })?;
    Ok(())
}

/// Compile FastC source code to C11
pub fn compile(source: &str, filename: &str) -> Result<String, CompileError> {
    let (c_code, _) = compile_with_options(source, filename, false)?;
    Ok(c_code)
}

/// Compile FastC source code to C11 with Power of 10 rule enforcement.
///
/// This is the workhorse entry. `compile_with_p10_and_discharge` is
/// the richer variant that returns the discharge report; this thin
/// wrapper preserves the existing signature for backward
/// compatibility.
pub fn compile_with_p10(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
) -> Result<(String, Option<String>), CompileError> {
    let (c, h, _) = compile_verified(
        source,
        filename,
        emit_header,
        p10_config,
        &crate::discharge::DischargeConfig::default(),
        &VerifyPolicy::default(),
    )?;
    Ok((c, h))
}

/// Same as `compile_with_p10` but also returns the SMT contract
/// discharge report. Callers that want to emit `discharge.json` or
/// surface proven-vs-runtime counts use this entry; everyone else
/// uses the thin wrapper above.
///
/// Runs at the default level (V2, raised per function by `@verify`)
/// and does **not** enforce V3: an unproven V3 obligation is reported,
/// not an error. `fastc prove` relies on that to print the full report.
/// Use [`compile_verified`] to enforce the level.
pub fn compile_with_p10_and_discharge(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    run_pipeline(
        source,
        filename,
        emit_header,
        p10_config,
        discharge_config,
        &VerifyPolicy::default(),
        Vec::new(),
        false,
        None,
    )
}

/// Like [`compile_with_p10_and_discharge`], at an explicit verification
/// level. Reports, but does not enforce, V3; see [`compile_verified`].
pub fn compile_with_policy(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    run_pipeline(
        source,
        filename,
        false,
        p10_config,
        discharge_config,
        policy,
        Vec::new(),
        false,
        None,
    )
}

/// The discharge report [`compile_with_policy`] returns, without
/// generating the C when the report does not depend on it (no
/// `@panics(never)` function or `@example`). `fastc prove` and the
/// misleading-contract lints of `fastc check` use this: the C they would
/// throw away is a sixth of a warm `fastc prove` at 100K lines (#231).
pub fn verify_with_policy(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<crate::discharge::DischargeReport, CompileError> {
    run_pipeline_for(
        source,
        filename,
        false,
        p10_config,
        discharge_config,
        policy,
        Vec::new(),
        false,
        None,
        Emission::ReportOnly,
    )
    .map(|(_, _, report)| report)
}

/// Compile at a verification level and enforce it: when any obligation
/// runs at V3 (the policy's level, or a function's `@verify(V3)`) and is
/// not proven, fail with one diagnostic per unproven obligation.
pub fn compile_verified(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    let out = run_pipeline(
        source,
        filename,
        emit_header,
        p10_config,
        discharge_config,
        policy,
        Vec::new(),
        true,
        None,
    )?;
    Ok(out)
}

/// Like [`compile_verified`], with basename-only C source maps. Module,
/// manifest and specification lookup still use the actual entry path.
pub fn compile_reproducible(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    run_pipeline_for(
        source,
        filename,
        emit_header,
        p10_config,
        discharge_config,
        policy,
        Vec::new(),
        true,
        None,
        Emission::Reproducible { keep_checks: false },
    )
}

/// Apply the V3 gate to a finished report.
fn enforce(
    report: &crate::discharge::DischargeReport,
    policy: &VerifyPolicy,
    source: &str,
    solver: crate::discharge::Solver,
) -> Result<(), CompileError> {
    // `[verification] require_termination` (#294): every function at V3
    // proven to terminate.
    let termination = if policy.require_termination {
        crate::termination::require_gate(&report.terminates, source)
    } else {
        Vec::new()
    };
    // A cross-check disagreement (#90) fails the build at every level.
    if !crate::verify::any_v3(report) && report.disagreements().is_empty() {
        return if termination.is_empty() {
            Ok(())
        } else {
            Err(CompileError::multiple(termination))
        };
    }
    let z3 = crate::discharge::SmtBackend::detect_for(solver).is_available();
    match crate::verify::gate(report, policy, source, z3) {
        Ok(()) if termination.is_empty() => Ok(()),
        Ok(()) => Err(CompileError::multiple(termination)),
        Err(e) if termination.is_empty() => Err(e),
        Err(e) => {
            let mut all = vec![e];
            all.extend(termination);
            Err(CompileError::multiple(all))
        }
    }
}

/// The one compilation pipeline. `fastc compile` and `fastc build` both
/// go through here, so every pass (including contract discharge) runs
/// identically whichever entry point the user picked.
#[allow(clippy::too_many_arguments)] // one private entry behind the public wrappers
fn run_pipeline(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    enforce_v3: bool,
    tests: Option<&mut (Vec<crate::testrun::TestCase>, SourceFiles)>,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    run_pipeline_for(
        source,
        filename,
        emit_header,
        p10_config,
        discharge_config,
        policy,
        dep_dirs,
        enforce_v3,
        tests,
        Emission::Normal,
    )
}

/// Compute stack bounds for every emitted user function.
pub fn stack_report(source: &str, filename: &str) -> Result<crate::stack::Report, CompileError> {
    let cfg = crate::prove::discharge_config(filename, &Default::default());
    let policy = crate::prove::policy_for(filename, None);
    run_pipeline_for(
        source,
        filename,
        false,
        P10Config::standard(),
        &cfg,
        &policy,
        Vec::new(),
        false,
        None,
        Emission::Stack,
    )
    .map(|(_, _, report)| report.stack)
}

#[derive(Clone, Copy, PartialEq)]
enum Emission {
    /// Test runner only: report unproven panic claims and execute with guards.
    DiagnosticTests,
    ReportOnly,
    Normal,
    KeepChecks,
    Reproducible {
        keep_checks: bool,
    },
    /// Normal C, and the stack report is always computed (`fastc stack`).
    Stack,
}

/// [`run_pipeline`]; with `Emission::ReportOnly`, the C is returned empty and
/// is not generated at all unless the report needs it: lowering is what
/// finds the trap sites a `@panics(never)` function must prove
/// unreachable (#179) and the traps a V3 function's C keeps (RFC 0014),
/// and nothing else in the report comes from it.
#[allow(clippy::too_many_arguments)]
fn run_pipeline_for(
    source: &str,
    filename: &str,
    emit_header: bool,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    enforce_v3: bool,
    tests: Option<&mut (Vec<crate::testrun::TestCase>, SourceFiles)>,
    emission: Emission,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    // A build goes module by module too (RFC 0015, #231): an unchanged
    // module's obligations, and its C, come from its record. Not a build
    // that keeps proven checks (it lowers twice), records a proof bundle
    // (#184), or computes the stack report (it reads the whole C).
    let reproducible = matches!(emission, Emission::Reproducible { .. });
    if matches!(
        emission,
        Emission::Normal | Emission::Reproducible { keep_checks: false }
    ) && tests.is_none()
        && discharge_config.cache_root.is_some()
        && !crate::discharge::recording()
    {
        let config = config_key(p10_config.clone(), discharge_config, policy, emit_header);
        let smt = crate::discharge::SmtBackend::detect_for(discharge_config.solver).identity();
        // The file name is in the C (`#line`), and fixes how every other
        // file's path is written there.
        let mode = format!(
            "build {} z3={} repro={reproducible} file={}",
            config, smt, filename
        );
        for no_hits in [false, true] {
            let analyzed = analyze_once(
                source,
                filename,
                p10_config.clone(),
                discharge_config,
                policy,
                dep_dirs.clone(),
                &|_| true,
                emit_header,
                false,
                false,
                Some((mode.clone(), true, no_hits, true)),
            );
            let (analyzed, _, pending) = match analyzed {
                Ok(a) => a,
                Err(Retry::Decode) if !no_hits => continue,
                Err(e) => return Err(e.into_error()),
            };
            let elision = pending.as_ref().map(|p| p.elision.clone());
            let out = finish_pipeline(
                analyzed,
                source,
                filename,
                emit_header,
                discharge_config,
                policy,
                enforce_v3,
                None,
                emission,
                elision,
            );
            if let Some(p) = pending {
                // A record that did not hold (a callee's body changed what
                // its callers may assume, or what an elided function's C
                // depends on changed): build again, eliding nothing.
                if !p.session.validate(&p.elision) {
                    if !no_hits {
                        crate::timing::record_query("build(records stale)", false);
                        continue;
                    }
                } else if out.is_ok() {
                    let _t = crate::timing::scope("query_store");
                    p.session.store_records(&p.elision);
                }
            }
            return out;
        }
        unreachable!("the second build elides nothing, so its records hold");
    }
    // A proof (`fastc prove`: no C wanted) goes module by module.
    let analyzed = analyze_for(
        source,
        filename,
        p10_config,
        discharge_config,
        policy,
        dep_dirs,
        &|_| true,
        emit_header,
        tests.is_some(),
        false,
        emission == Emission::ReportOnly && tests.is_none(),
    )?;
    finish_pipeline(
        analyzed,
        source,
        filename,
        emit_header,
        discharge_config,
        policy,
        enforce_v3,
        tests,
        emission,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_pipeline(
    analyzed: Analyzed,
    source: &str,
    filename: &str,
    emit_header: bool,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    enforce_v3: bool,
    tests: Option<&mut (Vec<crate::testrun::TestCase>, SourceFiles)>,
    emission: Emission,
    elision: Option<std::rc::Rc<crate::db::units::Elision>>,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    let (mono_ast, discharge_report, refinements, files) = analyzed;
    // A build eliding unchanged modules (RFC 0015): their functions' C is
    // replayed from their records, and the C of the functions of the
    // modules it records is noted for them.
    let elision = elision.filter(|e| e.lowering());
    if enforce_v3 {
        let _t = crate::timing::scope("gates");
        // A `@stub` (#268) first: its own obligations failing is expected.
        crate::verify::stub_gate(&discharge_report, policy, source)
            .map_err(|e| e.relocate(&files))?;
        enforce(&discharge_report, policy, source, discharge_config.solver)
            .map_err(|e| e.relocate(&files))?;
        crate::verify::examples_gate(&discharge_report, policy, source)
            .map_err(|e| e.relocate(&files))?;
        // `@alloc(none)` / `@alloc(bounded)` (#295), at every level.
        crate::alloc_check::gate(&discharge_report.alloc, source)
            .map_err(|e| e.relocate(&files))?;
        // `@terminates` (#294): decided by proofs, at every level.
        crate::termination::gate(&discharge_report.terminates, source)
            .map_err(|e| e.relocate(&files))?;
    }
    // At V3 the generated C is needed too: a trap left in it that no
    // obligation describes fails the verdict (RFC 0014).
    let v3 = policy.level == VerifyLevel::V3
        || crate::verify::declared_levels(&mono_ast)
            .values()
            .any(|l| *l == VerifyLevel::V3);
    if emission == Emission::ReportOnly
        && tests.is_none()
        && !v3
        && !crate::verify::needs_proofs(&mono_ast)
    {
        return Ok((String::new(), None, discharge_report));
    }
    // `become` (RFC 0024): an `@ensures` can't be checked at a tail call.
    crate::tailcall::ensures_gate(&mono_ast, &discharge_report, source)
        .map_err(|e| e.relocate(&files))?;
    let error_files = files.clone();
    // V3 and @panics(never) inspect the ordinary lowered body. Retain
    // guards only in a second pass so they cannot change either verdict.
    let retained = matches!(
        emission,
        Emission::KeepChecks | Emission::Reproducible { keep_checks: true }
    )
    .then(|| refinements.clone());
    let prepare_lowerer = |report, refinements, mut files: SourceFiles| {
        let mut lowerer = Lower::new();
        lowerer.set_discharge(report);
        lowerer.set_refinements(refinements, emit_header);
        lowerer.set_verify_level(policy.level);
        let label = if matches!(emission, Emission::Reproducible { .. }) {
            files.use_basenames();
            Path::new(filename)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(filename)
        } else {
            filename
        };
        lowerer.set_source(source, label);
        lowerer.set_files(files);
        lowerer
    };
    let mut discharge_report = discharge_report;
    let (mut c_ast, trap_facts, recorded) = time_pass("lower", || {
        // The report goes to the lowerer and comes back: at 100K lines a
        // copy of it costs 0.1 s of every build (#231).
        let mut lowerer =
            prepare_lowerer(std::mem::take(&mut discharge_report), refinements, files);
        let c = crate::db::units::with_elision(elision.clone(), || lowerer.lower(&mono_ast));
        if let Some(tests) = tests {
            *tests = (lowerer.take_tests(), error_files.clone());
        }
        // The functions whose C is recorded, with their lowering context.
        let mut recorded = Vec::new();
        if let Some(e) = &elision {
            for (start, art) in lowerer.take_artifacts() {
                if e.collects_lowering(start) && !art.table {
                    let context = lowerer.lowering_context(&art.mangled, start);
                    recorded.push((start, art, context));
                }
            }
        }
        discharge_report = lowerer.take_discharge();
        (c, lowerer.take_trap_facts(), recorded)
    });
    // RFC 0014: no runtime trap may remain in a V3 function's C, even
    // one no obligation describes (an unmodelled body, a missing return).
    discharge_report.residual = time_pass("residual", || {
        crate::verify::residual_traps(&discharge_report, &trap_facts)
    });
    if enforce_v3 {
        crate::verify::residual_gate(&discharge_report, policy, source)
            .map_err(|e| e.relocate(&error_files))?;
    }
    // `@panics(never)` (#179): every trap site each such function can
    // reach must be proven unreachable, at any level. Needs the C.
    if discharge_report.prelude_proved || trap_facts.values().any(|f| f.user && f.never) {
        let _t = crate::timing::scope("panics");
        let smt = crate::discharge::SmtBackend::detect_for(discharge_config.solver)
            .with_rlimit(discharge_config.smt_rlimit)
            .with_rlimit_max(discharge_config.smt_rlimit_max);
        let calls = crate::panics::call_spans(&mono_ast);
        discharge_report.panics = crate::panics::analyze(
            &discharge_report,
            &trap_facts,
            &crate::panics::Solver {
                smt: discharge_config.syntactic.then_some(&smt),
                calls: Some(&calls),
                timeout_ms: discharge_config.smt_budget_ms,
                cache_root: discharge_config.cache_root.as_deref(),
            },
        );
        if enforce_v3 && emission != Emission::DiagnosticTests {
            crate::panics::gate(&discharge_report.panics, source)
                .map_err(|e| e.relocate(&error_files))?;
        }
    }

    if let Some(refinements) = retained {
        let mut lowerer =
            prepare_lowerer(discharge_report.clone(), refinements, error_files.clone());
        lowerer.keep_checks = true;
        c_ast = time_pass("lower_kept_checks", || lowerer.lower(&mono_ast));
    }
    let (c_code, header) = time_pass("emit", || {
        let mut emitter = Emitter::new();
        if elision.is_some() {
            emitter.capture_bodies();
        }
        // A build split into units (RFC 0015 phase 3) gets them with the
        // single file, from one emission.
        let c_code = match SPLIT.with(|s| s.borrow().clone()) {
            Some(stem) => {
                let (c, units) = emitter.emit_split(&c_ast, &stem);
                SPLIT_OUT.with(|o| *o.borrow_mut() = Some(units));
                c
            }
            None => emitter.emit(&c_ast),
        };
        let header = if emit_header {
            let module_name = std::path::Path::new(filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("module");
            Some(emitter.emit_header(&c_ast, module_name))
        } else {
            None
        };
        if let Some(e) = &elision {
            // What a later build replays of each function lowered here.
            let bodies = emitter.take_bodies();
            let defs: HashMap<&str, &crate::lower::CFnDef> =
                c_ast.fn_defs.iter().map(|d| (d.name.as_str(), d)).collect();
            for (start, art, context) in &recorded {
                if let (Some(body), Some(def), Some(facts)) = (
                    bodies.get(&art.c_name),
                    defs.get(art.c_name.as_str()),
                    trap_facts.get(&art.mangled),
                ) {
                    e.note_lowered(
                        *start,
                        crate::db::units::LoweredRec::new(
                            body.clone(),
                            def,
                            art,
                            facts,
                            context.clone(),
                        ),
                    );
                }
            }
        }
        (c_code, header)
    });

    if emission == Emission::Stack || trap_facts.values().any(|f| f.stack_limit.is_some()) {
        let _t = crate::timing::scope("stack");
        discharge_report.stack = crate::stack::analyze(&c_code, &trap_facts, source)
            .map_err(|e| e.relocate(&error_files))?;
    }
    Ok((c_code, header, discharge_report))
}

/// Compile `source` as a test program (`fastc test`, #190): the test
/// functions are kept, the program's `main` is removed, and a runner
/// `main` is appended that runs the test whose index is its one argument
/// ([`crate::testrun::runner_main`]). Verification runs at `policy` as in
/// a build (V3 enforced), except that a test's own obligations stay at
/// V2 unless it carries `@verify(V3)`. Returns the C code, the tests in
/// index order and the discharge report.
pub fn compile_tests(
    source: &str,
    filename: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<crate::testrun::TestProgram, CompileError> {
    compile_test_runner(source, filename, dep_dirs, discharge_config, policy, false)
}

pub(crate) fn compile_test_runner(
    source: &str,
    filename: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    ignore_claims: bool,
) -> Result<crate::testrun::TestProgram, CompileError> {
    let mut found = (Vec::new(), SourceFiles::default());
    let (c_code, _, report) = run_pipeline_for(
        source,
        filename,
        false,
        P10Config::standard(),
        discharge_config,
        policy,
        dep_dirs,
        true,
        Some(&mut found),
        if ignore_claims {
            Emission::DiagnosticTests
        } else {
            Emission::Normal
        },
    )?;
    Ok(test_program(c_code, report, found, source, filename))
}

/// Compile a selected, spec-bound subset through the same V3 and lowering gates as a test build.
pub(crate) fn compile_order(
    ast: File,
    files: SourceFiles,
    source: &str,
    filename: &str,
) -> Result<crate::testrun::TestProgram, CompileError> {
    let policy = crate::prove::policy_for(filename, Some(VerifyLevel::V3));
    let cfg = crate::prove::discharge_config(filename, &Default::default());
    let (mono, report, refinements) = crate::diag::files::with_files(&files, || {
        analyze_loaded(
            ast,
            source,
            P10Config::standard(),
            &cfg,
            &policy,
            &|_| true,
            false,
            true,
            false,
        )
    })
    .map_err(|e| e.relocate(&files))?;
    let mut found = Default::default();
    let (code, _, report) = finish_pipeline(
        (mono, report, refinements, files),
        source,
        filename,
        false,
        &cfg,
        &policy,
        true,
        Some(&mut found),
        Emission::Normal,
        None,
    )?;
    Ok(test_program(code, report, found, source, filename))
}

fn test_program(
    mut c_code: String,
    report: crate::discharge::DischargeReport,
    found: (Vec<crate::testrun::TestCase>, SourceFiles),
    source: &str,
    filename: &str,
) -> crate::testrun::TestProgram {
    let (mut tests, files) = found;
    // Each `@example` with values (#180) is a test too: call the function
    // and trap unless it returns the expected value.
    c_code.push_str(&crate::testrun::example_tests(
        &report, source, filename, &files, &mut tests,
    ));
    c_code.push_str(&crate::testrun::runner_main(&tests));
    crate::testrun::TestProgram {
        c_code,
        tests,
        report,
    }
}

/// Check `source` and prove the contracts of the functions `keep` selects
/// (by mangled name), without lowering to C. Every check `compile` runs
/// runs here too, so a source this accepts compiles. `fastc mutate` uses
/// it to re-prove one function of each mutant.
pub fn prove_functions(
    source: &str,
    filename: &str,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    keep: &dyn Fn(&str) -> bool,
) -> Result<crate::discharge::DischargeReport, CompileError> {
    analyze(
        source,
        filename,
        P10Config::standard(),
        discharge_config,
        policy,
        Vec::new(),
        keep,
        false,
        false,
    )
    .map(|(_, report, _, _)| report)
}

/// The front half of [`run_pipeline`]: everything up to and including
/// contract discharge, for the user functions `keep` selects. `exported`
/// is true when a C header is emitted, so C code may call any function.
/// Also returns the module and prelude files, whose spans
/// [`load_modules`] shifted. Errors are already relocated to them.
#[allow(clippy::too_many_arguments)]
fn analyze(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    keep: &dyn Fn(&str) -> bool,
    exported: bool,
    tests: bool,
) -> Result<Analyzed, CompileError> {
    analyze_for(
        source,
        filename,
        p10_config,
        discharge_config,
        policy,
        dep_dirs,
        keep,
        exported,
        tests,
        false,
        false,
    )
}

/// [`analyze`]; with `lints_only`, the discharge pass runs the
/// misleading-contract lints and generates no obligations, so the
/// report holds the lints alone. With `proving` (`fastc prove`), unchanged
/// modules are proven from their records (RFC 0015 phase 2).
#[allow(clippy::too_many_arguments)]
fn analyze_for(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    keep: &dyn Fn(&str) -> bool,
    exported: bool,
    tests: bool,
    lints_only: bool,
    proving: bool,
) -> Result<Analyzed, CompileError> {
    // `fastc check` (the lints alone) checks module by module (phase 1),
    // `fastc prove` proves module by module (phase 2) when it may use the
    // on-disk caches, below V3 (a V3 proof reads the generated C, RFC
    // 0014). A proof bundle (#184) needs every query really
    // issued, so it proves everything.
    let config = config_key(p10_config.clone(), discharge_config, policy, exported);
    let mode = if tests {
        None
    } else if lints_only {
        Some((format!("check-lints {}", config), false))
    } else if proving
        && discharge_config.cache_root.is_some()
        && policy.level != VerifyLevel::V3
        && !crate::discharge::recording()
    {
        let smt = crate::discharge::SmtBackend::detect_for(discharge_config.solver).identity();
        Some((format!("prove {} z3={}", config, smt), true))
    } else {
        None
    };
    let run = |no_hits: bool| {
        analyze_once(
            source,
            filename,
            p10_config.clone(),
            discharge_config,
            policy,
            dep_dirs.clone(),
            keep,
            exported,
            tests,
            lints_only,
            mode.clone().map(|(m, prove)| (m, prove, no_hits, false)),
        )
        .map(|(analyzed, valid, _)| (analyzed, valid))
    };
    match run(false) {
        Ok((analyzed, true)) => Ok(analyzed),
        // A module proven from its record assumed a callee's `@ensures`
        // that may no longer be assumed (or the reverse), or a record did
        // not decode: run again, eliding nothing.
        Ok((_, false)) | Err(Retry::Decode) => Ok(run(true).map_err(Retry::into_error)?.0),
        Err(Retry::Error(e)) => Err(e),
    }
}

/// The check configuration, for the keys of per-module records: what the
/// passes run and how, without the cache's own location.
fn config_key(
    p10_config: P10Config,
    cfg: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    exported: bool,
) -> String {
    format!(
        "{:?} enable={} syntactic={} budget={} rlimit={} rlimit_max={} lint_smt={} solver={} \
         cache={} {:?} exported={} fault={:?}",
        p10_config,
        cfg.enable,
        cfg.syntactic,
        cfg.smt_budget_ms,
        cfg.smt_rlimit,
        // The ceiling of adaptive effort (#281) changes verdicts too.
        cfg.rlimit_max(),
        cfg.lint_smt,
        cfg.solver,
        cfg.cache_root.is_some(),
        policy,
        exported,
        // An injected fault (`FASTC_FAULT`, the soundness tests) changes
        // what the passes decide, and records made without it must not
        // stand in for its runs.
        std::env::var("FASTC_FAULT").ok().filter(|v| !v.is_empty())
    )
}

/// A per-module session whose records are stored after the C is
/// generated: a build's records carry each function's C (RFC 0015).
struct PendingRecords {
    session: crate::db::units::Session,
    elision: std::rc::Rc<crate::db::units::Elision>,
}

/// One run of [`analyze_for`]. `mode` is the per-module session's
/// configuration, whether it proves, whether it must elide nothing, and
/// whether it is a build's (its records carry C, and are left to the
/// caller to store once the C is generated: the third result). Also
/// returns whether every record it used held
/// ([`crate::db::units::Session::validate`]).
#[allow(clippy::too_many_arguments)]
fn analyze_once(
    source: &str,
    filename: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    keep: &dyn Fn(&str) -> bool,
    exported: bool,
    tests: bool,
    lints_only: bool,
    mode: Option<(String, bool, bool, bool)>,
) -> Result<(Analyzed, bool, Option<PendingRecords>), Retry> {
    let tokens = time_pass("lex", || {
        let lexer = Lexer::new(source);
        strip_comments(lexer.collect())
    });

    let (mut ast, closures) = time_pass("parse", || {
        let mut parser = Parser::new(&tokens, source, filename);
        parser.parse_file().map(|f| (f, parser.closures()))
    })?;

    let lowering = mode.as_ref().is_some_and(|m| m.3);
    let mut session = mode.and_then(|(mode, prove, no_hits, lower)| {
        let s = check_session(filename, mode, prove, &p10_config)?;
        let s = if lower { s.lowering() } else { s };
        Some(if no_hits { s.without_hits() } else { s })
    });
    if let Some(s) = session.as_mut() {
        s.add_unit(
            filename,
            Vec::new(),
            0,
            source,
            None,
            &tokens,
            &ast,
            closures,
        );
    }
    let (files, _) = load_modules_in(&mut ast, filename, source, dep_dirs, &mut session)?;
    // A program whose proof reads its generated C is proven whole: one
    // with `@panics(never)` or `@example` (a spec may give them, #24, so
    // this is only known after binding), or with a `@verify(V3)` function
    // (RFC 0014: V3 checks the C for residual traps). A build's records
    // carry each function's C and trap facts, so it may elide at V3.
    if let Some(s) = &session
        && s.proving()
        && s.elided_count() > 0
        && (crate::verify::needs_proofs(&ast)
            || (!lowering
                && crate::verify::declared_levels(&ast)
                    .values()
                    .any(|l| *l == VerifyLevel::V3)))
    {
        return Err(Retry::Decode);
    }
    let elision =
        plan_elision(session.as_ref(), source.len(), &files).map_err(|()| Retry::Decode)?;
    let (trust, analyzed) = crate::db::units::with_elision(elision.clone(), || {
        // The assumptions ledger (#183) needs the program as written,
        // modules included and before the prelude is added (the prelude is
        // trusted and listed as such, not walked).
        let trust = time_pass("trust_surface", || {
            crate::trust_surface::TrustSurface::collect(&ast, exported)
        });
        let analyzed = crate::diag::files::with_files(&files, || {
            analyze_loaded(
                ast,
                source,
                p10_config,
                discharge_config,
                policy,
                keep,
                exported,
                tests,
                lints_only,
            )
        });
        (trust, analyzed)
    });
    let (mono_ast, mut report, refinements) = analyzed.map_err(|e| e.relocate(&files))?;
    let mut valid = true;
    let mut pending = None;
    if let (Some(s), Some(e)) = (session, elision) {
        if lowering {
            pending = Some(PendingRecords {
                session: s,
                elision: e,
            });
        } else {
            let _t = crate::timing::scope("query_store");
            valid = s.validate(&e);
            if valid {
                s.store_records(&e);
            }
        }
    }
    report.trust = trust;
    Ok(((mono_ast, report, refinements, files), valid, pending))
}

/// What [`analyze`] returns: the monomorphized AST, the discharge
/// report, the refinements and the module and prelude files.
type Analyzed = (
    File,
    crate::discharge::DischargeReport,
    crate::refine::Refinements,
    SourceFiles,
);

/// [`analyze`] after parsing and module loading.
#[allow(clippy::too_many_arguments)] // `analyze`'s arguments, passed through
fn analyze_loaded(
    ast: File,
    source: &str,
    p10_config: P10Config,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    keep: &dyn Fn(&str) -> bool,
    exported: bool,
    tests: bool,
    lints_only: bool,
) -> Result<
    (
        File,
        crate::discharge::DischargeReport,
        crate::refine::Refinements,
    ),
    CompileError,
> {
    // Inject the built-in prelude (Eq/Ord/Copy traits + primitive impls)
    // before any further pass — these declarations become part of the
    // user's compilation unit. See `crate::prelude`.
    let (ast, prelude_fns) = time_pass("prelude", || {
        let prelude = crate::db::units::prelude_items();
        let names = (
            crate::prelude::fn_names(&prelude),
            crate::prelude::generic_fn_names(&prelude),
        );
        (prepend_items(prelude, ast), names)
    });

    // Lift impl blocks' methods to free `Type_method` functions. The
    // original `Item::Impl` and `Item::Trait` items remain so resolve,
    // typecheck, and mono can read the trait-impl table.
    let ast = time_pass("desugar", || desugar(&ast));
    // Type aliases are expanded here; refinements are recorded for the
    // later passes (#22).
    let (ast, mut refinements) = time_pass("refine", || crate::refine::prepare(ast, source))?;

    // Resolve, and rewrite every reference to a module item to the
    // canonical path the resolver bound it to, so typecheck, mono and
    // lowering never re-resolve a bare name against a different module
    // (issues #114, #118, #124).
    let (ast, symbols) = time_pass("resolve", || Resolver::resolve_and_qualify(source, ast))?;

    let (ast, mut types) = time_pass("typecheck", || {
        let (ast, mut typechecker) = typecheck_unit(ast, source, &symbols, &refinements)?;
        refinements.add_flows(typechecker.take_refine_flows());
        Ok::<_, CompileError>((ast, typechecker.take_types()))
    })?;
    // Test functions are checked like any other function (#190). A
    // build then removes them, so they never reach verification or the
    // C output; a test build (`fastc test`) keeps them and removes the
    // program's `main` instead, whose place the test runner takes.
    if tests {
        crate::testrun::check_tests(&ast, source)?;
    }
    semantic_checks(&ast, source, p10_config)?;
    let ast = time_pass("strip_attach", || {
        let ast = if tests {
            strip_main(ast)
        } else {
            strip_test_fns(ast)
        };
        refinements.attach(&ast);
        ast
    });

    // Generic functions are erased here; every call site is rewritten to the
    // mangled specialized name. Non-generic programs see no change.
    let (mono_ast, instances) = time_pass("mono", || {
        crate::mono::monomorphize_with_instances(&ast, &symbols, source)
    })?;
    specialise_user_types(&mut types, &instances, &prelude_fns);
    // A run that proves the prelude (`DischargeConfig::prove_prelude`)
    // gives its proven generic functions' specialisations the types of
    // the generic body, including instances not needed by user builds.
    if discharge_config.prove_prelude {
        let proven = crate::prelude::proven_by_build_names(&mono_ast.items);
        for (mangled, generic, subst) in &instances {
            if proven.contains(mangled) {
                types.specialise(mangled, generic, subst);
            }
        }
    }
    // The verifier reads generic enum instances by the names mono gave them.
    time_pass("remap_types", || {
        crate::mono::remap_types(&mut types, &ast, &mono_ast)
    });

    // Stage 2.1 — collect contract obligations and run the three-tier
    // pipeline (syntactic → SMT → runtime). Cheap when `discharge_config.enable`
    // is false: tier-1 still runs (trivial constants) but no external
    // process is spawned. The report flows downstream to the lower
    // pass so proven obligations elide their `fc_trap` guard.
    //
    // K1: discharge runs AFTER mono so method calls like `c.add(5)` have
    // already been rewritten to `Counter_add(&c, 5)`. The call-site
    // discharger looks up callees by mangled free-function name; method
    // syntax in the pre-mono AST wouldn't resolve to the lifted target.
    //
    // Verification levels: a V3 obligation anywhere (build level or a
    // function's `@verify(V3)`) needs the SMT tier, so it is switched on
    // here whatever the caller asked for. Each obligation then records
    // its owner's effective level, which the V3 gate and the report read.
    let declared = crate::verify::declared_levels(&mono_ast);
    // `@panics(never)` (#179) and `@example` (#180) are decided by proofs
    // at every level, so they switch the SMT tier on as V3 does.
    let v3 = policy.level == VerifyLevel::V3 || declared.values().any(|l| *l == VerifyLevel::V3);
    // A V3 run requires its solver even for a program with zero obligations.
    if v3 && !lints_only {
        let backend = crate::discharge::SmtBackend::detect_for(discharge_config.solver);
        if !backend.is_available() {
            return Err(CompileError::verification(
                backend.missing().unwrap_or_else(|| {
                    "V3 needs the Z3 SMT solver, and `z3` is not on PATH".into()
                }),
                0..0,
                source,
                "install z3 or set FASTC_Z3 to its path. For cvc5 set FASTC_CVC5.",
            ));
        }
    }
    // So is `@terminates` (#294).
    let needs_smt =
        v3 || crate::verify::needs_proofs(&mono_ast) || crate::termination::claimed(&mono_ast);
    let raised;
    let discharge_config = if needs_smt && !discharge_config.enable {
        raised = crate::discharge::DischargeConfig {
            enable: true,
            ..discharge_config.clone()
        };
        &raised
    } else {
        discharge_config
    };
    let discharge_report = time_pass("discharge", || {
        // The prelude's functions, and the specialisations of its
        // generic ones, are skipped: their checks stay in the C, and the
        // report (and the V3 gate) cover the user's code.
        let program = if lints_only {
            crate::discharge::lint_program
        } else {
            crate::discharge::discharge_program
        };
        // fastC's own tests prove the prelude's `@verify(V3)` functions
        // in place (`DischargeConfig::prove_prelude`).
        let proven_by_build = crate::prelude::proven_by_build_names(&mono_ast.items);
        let prove_prelude = discharge_config.prove_prelude;
        let mut report = time_pass("discharge_program", || {
            program(
                &mono_ast,
                Some(&types),
                Some(&refinements),
                discharge_config,
                policy.level,
                &|name| {
                    (crate::prelude::is_prelude_fn(&prelude_fns.0, &prelude_fns.1, name)
                        && !(prove_prelude && proven_by_build.contains(name)))
                        || !keep(name)
                },
            )
        });
        // Resolve cast diagnostics after cache reuse: a function can move
        // without changing its proof or the IDs of its assertions.
        let mut cast_lines = std::collections::HashMap::new();
        for ob in &report.obligations {
            if ob.kind == crate::discharge::ObligationKind::Assert {
                cast_lines.insert(ob.id.clone(), ob.span.start);
            }
        }
        for ob in &mut report.obligations {
            if let crate::discharge::Status::Disproved { reason, .. }
            | crate::discharge::Status::Runtime { reason } = &mut ob.status
                && let Some(rest) = reason.strip_prefix(crate::discharge::CAST_RANGE)
                && let Some((id, _)) = rest.split_once(": ")
                && let Some(pos) = cast_lines.get(id)
                && let Some((line, _)) = crate::diag::json::line_col(source, *pos)
            {
                reason.push_str(&format!(" at line {line}"));
            }
        }
        // Calls into the prelude: reported, but their callee's entry
        // check always stays (#169).
        for o in report.obligations.iter_mut() {
            if o.kind == crate::discharge::ObligationKind::CallSite
                && let Some((_, callee)) = o.function.rsplit_once("->")
                && crate::prelude::is_prelude_fn(
                    &prelude_fns.0,
                    &prelude_fns.1,
                    &callee.replace("::", "__"),
                )
            {
                o.prelude_callee = true;
            }
        }
        crate::verify::assign_levels(&mut report, &declared, policy.level);
        report.proven_by_build = proven_by_build;
        report.prelude_proved = prove_prelude;
        if tests {
            // A test's own checks are what running it exercises, so they
            // stay at V2 or below unless the test says `@verify(V3)`.
            crate::verify::cap_test_levels(&mut report, &mono_ast, &declared);
        }
        // #87: entry checks every call site proves, in functions nothing
        // else can enter.
        time_pass("entry_checks", || {
            crate::discharge::plan_entry_checks(
                &mut report,
                &mono_ast,
                exported,
                discharge_config.enable,
            )
        });
        // Allocation (#295): a call-graph pass over the whole program.
        report.alloc = time_pass("alloc", || crate::alloc_check::analyze(&mono_ast));
        report
    });
    Ok((mono_ast, discharge_report, refinements))
}

/// Compile FastC source code to C11 with optional header generation
///
/// Uses standard Power of 10 config by default.
pub fn compile_with_options(
    source: &str,
    filename: &str,
    emit_header: bool,
) -> Result<(String, Option<String>), CompileError> {
    compile_with_p10(source, filename, emit_header, P10Config::standard())
}

/// Compile FastC source code to C11 with dependency support
///
/// This entry point is used by `BuildContext::compile` to pass dependency paths
/// through the module loader.
pub fn compile_project(
    source: &str,
    filename: &str,
    emit_header: bool,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
) -> Result<(String, Option<String>), CompileError> {
    let (c_code, header, _report) = compile_project_verified(
        source,
        filename,
        emit_header,
        dep_dirs,
        &crate::discharge::DischargeConfig::default(),
        &VerifyPolicy::default(),
    )?;
    Ok((c_code, header))
}

/// [`compile_project_verified`] without enforcing V3: the report of a
/// project build (dependencies loaded) whatever its verdicts. `fastc
/// assumptions` (#183) uses it.
pub fn compile_project_report(
    source: &str,
    filename: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<crate::discharge::DischargeReport, CompileError> {
    run_pipeline(
        source,
        filename,
        false,
        P10Config::standard(),
        discharge_config,
        policy,
        dep_dirs,
        false,
        None,
    )
    .map(|(_, _, report)| report)
}

thread_local! {
    /// The stem of the units a build asked for ([`compile_project_split`]).
    static SPLIT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The units emitted for it.
    static SPLIT_OUT: std::cell::RefCell<Option<crate::emit::Units>> =
        const { std::cell::RefCell::new(None) };
}

/// [`compile_project_verified`] (keeping proven checks with
/// `keep_checks`, #335), also splitting the C into translation units (RFC
/// 0015 phase 3, [`crate::emit::Units`]) whose shared header is
/// `<stem>_units.h`.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn compile_project_split(
    source: &str,
    filename: &str,
    emit_header: bool,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    keep_checks: bool,
    stem: &str,
) -> Result<
    (
        String,
        Option<String>,
        crate::discharge::DischargeReport,
        crate::emit::Units,
    ),
    CompileError,
> {
    with_split(stem, || {
        compile_project_for_build(
            source,
            filename,
            emit_header,
            dep_dirs,
            discharge_config,
            policy,
            keep_checks,
            false,
        )
    })
}

#[allow(clippy::type_complexity)]
pub(crate) fn with_split(
    stem: &str,
    compile: impl FnOnce() -> Result<
        (String, Option<String>, crate::discharge::DischargeReport),
        CompileError,
    >,
) -> Result<
    (
        String,
        Option<String>,
        crate::discharge::DischargeReport,
        crate::emit::Units,
    ),
    CompileError,
> {
    SPLIT.with(|s| *s.borrow_mut() = Some(stem.to_string()));
    let out = compile();
    SPLIT.with(|s| *s.borrow_mut() = None);
    let units = SPLIT_OUT
        .with(|o| o.borrow_mut().take())
        .unwrap_or_default();
    out.map(|(c, h, r)| (c, h, r, units))
}

/// `compile_project` at a verification level, enforcing V3 and
/// returning the discharge report. `fastc build` uses this.
pub fn compile_project_verified(
    source: &str,
    filename: &str,
    emit_header: bool,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    compile_project_for_build(
        source,
        filename,
        emit_header,
        dep_dirs,
        discharge_config,
        policy,
        false,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_project_for_build(
    source: &str,
    filename: &str,
    emit_header: bool,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    discharge_config: &crate::discharge::DischargeConfig,
    policy: &VerifyPolicy,
    keep_checks: bool,
    reproducible: bool,
) -> Result<(String, Option<String>, crate::discharge::DischargeReport), CompileError> {
    run_pipeline_for(
        source,
        filename,
        emit_header,
        P10Config::standard(),
        discharge_config,
        policy,
        dep_dirs,
        true,
        None,
        if reproducible {
            Emission::Reproducible { keep_checks }
        } else if keep_checks {
            Emission::KeepChecks
        } else {
            Emission::Normal
        },
    )
}

/// Load every `mod name;` of `ast` when `filename` is inside a project
/// (a `fastc.toml` above it), then bind every `@implements` to its spec
/// in the project's `specs/` (#24). Returns the module, spec and prelude
/// files with their base offsets, so later errors can be pointed at the
/// file they belong to ([`CompileError::relocate`], #42), and the spec
/// bindings. `source` is the entry file's text.
/// Every file a compilation of `source` (the entry file `filename`)
/// reads besides the entry file: module files, spec files and the
/// prelude, each at the base its spans start from. Empty when the file
/// does not parse or a module can't be loaded. For callers that print
/// `file:line:col` for obligation spans ([`locate`]).
pub fn source_files(source: &str, filename: &str) -> SourceFiles {
    let Ok(mut ast) = crate::parse(source, filename) else {
        return SourceFiles::default();
    };
    load_modules(&mut ast, filename, source, Vec::new())
        .map(|(files, _)| files)
        .unwrap_or_default()
}

/// `file:line:col` of `offset` (a merged-AST offset): in the entry file
/// `filename` (text `source`), or in the module file, spec file or the
/// prelude of `files` it belongs to.
pub fn locate(
    files: &SourceFiles,
    filename: &str,
    source: &str,
    offset: usize,
) -> Option<(String, usize, usize)> {
    match files.locate(offset) {
        Some(f) => {
            let (line, col) = crate::diag::json::line_col(&f.text, offset - f.base)?;
            Some((f.path.clone(), line, col))
        }
        None if offset < crate::diag::files::MODULE_BASE => {
            let (line, col) = crate::diag::json::line_col(source, offset)?;
            Some((filename.to_string(), line, col))
        }
        None => None,
    }
}

fn load_modules(
    ast: &mut File,
    filename: &str,
    source: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
) -> Result<(SourceFiles, Vec<crate::specfile::Binding>), CompileError> {
    load_modules_in(ast, filename, source, dep_dirs, &mut None)
}

/// [`load_modules`] for a per-module check: the loader parses through
/// `session` (see [`crate::deps::ModuleLoader::set_session`]).
fn load_modules_in(
    ast: &mut File,
    filename: &str,
    source: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    session: &mut Option<crate::db::units::Session>,
) -> Result<(SourceFiles, Vec<crate::specfile::Binding>), CompileError> {
    let mut files = expand_modules_in(ast, filename, source, dep_dirs, session)?;
    let project_root = find_project_root(Path::new(filename));
    let mut bindings = Vec::new();
    if crate::specfile::uses_implements(ast) {
        bindings = time_pass("spec_bind", || {
            let specs = match &project_root {
                Some(root) => crate::specfile::SpecSet::load(root, &mut files)?,
                None => crate::specfile::SpecSet::default(),
            };
            let dir = project_root
                .as_ref()
                .map(|r| r.join(crate::specfile::SPEC_DIR));
            crate::specfile::bind(ast, &specs, source, dir.as_deref())
                .map_err(|e| e.relocate(&files))
        })?;
    }
    files.add_prelude();
    Ok((files, bindings))
}

pub(crate) fn expand_modules(
    ast: &mut File,
    filename: &str,
    source: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
) -> Result<SourceFiles, CompileError> {
    expand_modules_in(ast, filename, source, dep_dirs, &mut None)
}

/// [`expand_modules`], with the loader parsing through `session`.
fn expand_modules_in(
    ast: &mut File,
    filename: &str,
    source: &str,
    dep_dirs: Vec<(String, std::path::PathBuf)>,
    session: &mut Option<crate::db::units::Session>,
) -> Result<SourceFiles, CompileError> {
    let source_path = Path::new(filename);
    let mut files = SourceFiles::default();
    let project_root = find_project_root(source_path);
    if let Some(project_root) = &project_root {
        let source_dir = source_path.parent().unwrap_or(Path::new("."));
        files = time_pass("module_load", || {
            let mut loader = ModuleLoader::with_dep_dirs(project_root, dep_dirs);
            loader.set_session(session.take());
            let expanded = time_pass("module_expand", || loader.expand_modules(ast, source_dir));
            *session = loader.take_session();
            expanded?;
            if let Some(s) = session.as_mut() {
                plan_units(ast, s).map_err(|e| e.relocate(loader.files()))?;
            }
            Ok::<_, CompileError>(loader.take_files())
        })?;
        // `[package] strict_modules = true` (#171): every inline `mod` in
        // the project's own files (the entry file and the module files
        // under its directory, not dependencies) needs a `//!` header.
        let strict = Manifest::load(&project_root.join("fastc.toml"))
            .map(|m| m.package.strict_modules)
            .unwrap_or(false);
        if strict {
            let canon = |p: &Path| {
                let p = if p.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    p
                };
                p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
            };
            let src_root = canon(source_dir);
            let in_project = |offset: usize| match files.locate(offset) {
                None => true,
                Some(f) => canon(Path::new(&f.path)).starts_with(&src_root),
            };
            crate::module_graph::check_strict(ast, source, &in_project)
                .map_err(|e| e.relocate(&files))?;
        }
    } else if ast
        .items
        .iter()
        .any(|i| matches!(i, crate::ast::Item::Mod(_)))
    {
        let source_dir = source_path.parent().unwrap_or(Path::new("."));
        let mut loader = ModuleLoader::with_dep_dirs(source_dir, dep_dirs);
        loader.expand_modules(ast, source_dir)?;
        files = loader.take_files();
    }
    // `embed("name")` constants (RFC 0026): read each declared data file,
    // check its size and its hash against fastc.lock.
    if crate::embed::uses_embed(ast) {
        time_pass("embed", || {
            crate::embed::resolve(ast, project_root.as_deref(), source)
                .map_err(|e| e.relocate(&files))
        })?;
    }
    Ok(files)
}

/// The entry file of the project `path` is in (`src/main.fc`, else
/// `src/lib.fc`), when `path` is another file of it: the file a module
/// file is checked through, so its references to other modules resolve
/// (#253). `None` outside a project, for the entry file itself, and when
/// the project has no entry file.
pub fn project_entry_for(path: &Path) -> Option<std::path::PathBuf> {
    let abs = std::path::absolute(path).ok()?;
    let root = find_project_root(&abs)?;
    let entry = ["src/main.fc", "src/lib.fc"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.exists())?;
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    (!same(&entry, &abs)).then_some(entry)
}

/// Find the project root by looking for fastc.toml
fn find_project_root(source_path: &Path) -> Option<std::path::PathBuf> {
    Manifest::find(source_path).map(|manifest_path| {
        manifest_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    })
}

/// Prepend the built-in prelude items (traits + primitive impls) to a
/// user file. The prelude provides `Eq`, `Ord`, `Copy` and the
/// corresponding primitive impls so bounded generics like
/// `fn max[T: Ord](...)` can be instantiated with primitive types.
fn prepend_prelude(user: File) -> File {
    prepend_items(crate::db::units::prelude_items(), user)
}

fn prepend_items(mut items: Vec<crate::ast::Item>, mut user: File) -> File {
    items.append(&mut user.items);
    File { items }
}

/// Remove the program's top-level `main` (a test build, #190): the test
/// runner's `main` takes its place.
fn strip_main(mut file: File) -> File {
    file.items
        .retain(|it| !matches!(it, crate::ast::Item::Fn(f) if f.name == "main"));
    file
}

/// B3: strip every `is_test=true` fn from the AST, after type checking
/// (#190), so test bodies don't end up in the user's binary. Walks inline `mod` bodies + `impl` method tables
/// too — `@test` is allowed anywhere a fn can be declared.
fn strip_test_fns(file: File) -> File {
    File {
        items: strip_test_items(file.items),
    }
}

fn strip_test_items(items: Vec<crate::ast::Item>) -> Vec<crate::ast::Item> {
    items
        .into_iter()
        .filter_map(|it| match it {
            crate::ast::Item::Fn(f) if f.is_test => None,
            crate::ast::Item::Mod(mut m) => {
                if let Some(body) = m.body.take() {
                    m.body = Some(strip_test_items(body));
                }
                Some(crate::ast::Item::Mod(m))
            }
            crate::ast::Item::Impl(mut block) => {
                block.methods.retain(|m| !m.is_test);
                Some(crate::ast::Item::Impl(block))
            }
            other => Some(other),
        })
        .collect()
}
