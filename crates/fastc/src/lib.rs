//! FastC transpiler - a C-like language that compiles to C11
//!
//! FastC is designed around NASA/JPL's "Power of 10" rules for
//! safety-critical code, providing strong static guarantees and
//! predictable behavior.

/// The fastC release version, `MAJOR.MINOR`. fastC versions have no patch
/// component (see VERSIONING.md); Cargo needs three parts, so the crate is
/// `MAJOR.MINOR.0` and the `.0` is never shown.
pub const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

pub mod adopt;
pub mod alloc_check;
pub mod annotation_check;
pub mod approvals;
pub mod assumptions;
pub mod ast;
pub mod bench;
pub mod build;
pub mod build_cache;
pub mod build_units;
pub mod bundle;
pub mod c_names;
pub mod cache_admin;
pub mod cap_check;
pub mod caps_report;
pub mod caps_summary;
pub mod consteval;
#[cfg(unix)]
pub mod daemon;
pub mod db;
pub mod deps;
pub mod desugar;
pub mod diag;
pub mod discharge;
pub mod elaborate;
pub mod embed;
pub mod emit;
pub mod examples;
pub mod fault;
pub mod fixit;
pub mod fmt;
pub mod guarantees;
pub mod guide;
pub mod lexer;
pub mod lower;
pub mod merge_gate;
pub mod module_graph;
pub mod mono;
pub mod mutate;
pub mod noalloc_check;
pub mod p10;
pub mod pancake;
pub mod panics;
pub mod parser;
pub mod plan;
pub mod prelude;
pub mod prove;
pub mod provenance;
pub mod refine;
pub mod resolve;
pub mod review;
pub mod runtime;
pub mod sbom;
pub mod scaffold;
pub mod spec_calls;
pub mod spec_diff;
pub mod specfile;
pub mod specgate;
pub mod stack;
pub mod stdlib_doc;
pub mod syntax_dump;
pub mod tailcall;
pub mod targets;
pub mod termination;
pub mod testrun;
pub mod timing;
pub mod trust_surface;
pub mod typecheck;
pub mod untrusted;
pub mod verify;
pub mod verify_all;
pub mod vir;

mod driver;

pub use ast::Item;
pub use build::{BuildContext, BuildError};
pub use deps::{Cache, Fetcher, Lockfile, Manifest, ModuleLoader, ModuleResolver};
pub use driver::{
    check, check_with_files, check_with_lints, check_with_p10, compile, compile_pancake,
    compile_project, compile_project_report, compile_project_split, compile_project_verified,
    compile_reproducible, compile_tests, compile_verified, compile_with_options, compile_with_p10,
    compile_with_p10_and_discharge, compile_with_policy, inferred_lets, locate, parse,
    parse_with_files, parse_with_modules, project_entry_for, prove_functions, source_files,
    spec_bindings, stack_report, type_table, verify_with_policy, vir_program,
};
pub use fmt::{check_formatted, format};
pub use p10::{ComplianceReport, P10Checker, P10Config, ProjectReport, SafetyLevel};
pub use scaffold::{BuildTemplate, ProjectType, create_project, init_project};
pub use timing::{CacheStatus, PassTiming, TimingReport};
