//! Lowering from FastC AST to C AST

mod c_ast;
mod checks;
mod prune;
mod sumtypes;
mod temporaries;
mod unused;

pub use c_ast::*;
pub(crate) use prune::body_refs;

use crate::ast;
use crate::c_names::{self, c_field_name, c_global_name, c_local_name};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Lowering pass
pub struct Lower {
    temp_counter: usize,
    in_unsafe: bool, // Track if currently in unsafe block (for runtime checks)
    /// Every `slice(T)` / `opt(T)` / `res(T, E)` instantiation used in
    /// the file, keyed by its emitted C struct name.
    generic_types: BTreeMap<String, CType>,
    /// Names declared in `extern "C"` blocks and `opaque` types. These
    /// are C's names, so they are never passed through
    /// [`c_global_name`].
    extern_names: HashSet<String>,
    /// C names of variadic extern functions (#181). Arguments past the
    /// named parameters get the casts of `variadic_c_type`.
    variadic_fns: HashSet<String>,
    /// Every `const` item, keyed by its module-mangled fastC name
    /// (`KB`, `net__PORT`).
    consts: HashMap<String, ConstInfo>,
    /// C function name -> lowered parameter types, so call arguments
    /// can be lowered against the parameter's type.
    fn_param_types: HashMap<String, Vec<CType>>,
    /// C struct name -> (C field name, field type), for typing field
    /// accesses and struct-literal fields.
    struct_fields: HashMap<String, Vec<(String, CType)>>,
    /// Type the expression currently being lowered must have, when the
    /// context fixes it (`let` annotation, return type, parameter type).
    /// Consumed (taken) on entry to `lower_expr`; only the constructors
    /// whose C type can't be inferred bottom-up (`some`, `ok`, `err`)
    /// and transparent wrappers (parens) look at it.
    expected_ty: Option<CType>,
    var_types: HashMap<String, CType>, // Track variable types for type inference
    module_path: Vec<String>,          // Stack of module names for name mangling
    /// Mangled-name → return type for every emitted function. Built by
    /// walking the post-mono AST before lowering bodies, so call-site
    /// temp generation (`__tmp0 = some_fn(...)`) gets the right type
    /// instead of falling back to `int32_t`.
    fn_return_types: HashMap<String, CType>,
    /// The current function's `@ensures` clauses. Cloned in at
    /// `lower_fn` entry and cleared on exit. Every `Stmt::Return`
    /// captured during body lowering injects an assert for each
    /// clause before the `return`; the magic identifier `result`
    /// inside each clause is rewritten to the captured return
    /// value's temp name.
    current_ensures: Vec<ast::Expr>,
    /// Return type of the function currently being lowered. Used
    /// to type the `__ensures_result` capture variable.
    current_return_type: Option<CType>,
    /// Stage 2.1 discharge report — drives the "skip the
    /// `fc_trap` for proven obligations" optimization. `None` when
    /// the driver doesn't supply a report (test harnesses, the
    /// `compile()` entry point that doesn't touch contracts).
    discharge: Option<crate::discharge::IndexedReport>,
    /// Name of the function currently being lowered. The discharge
    /// report keys obligations by function name, so the ensures
    /// discharge check at every `return` needs to know which function
    /// it's inside. Set on `lower_fn` entry, cleared on exit.
    current_fn_name: String,
    /// The C name and parameters of the function being lowered, for a
    /// self tail call (`become`, RFC 0024), which jumps back to its entry
    /// with new parameter values; and whether one did.
    current_c_fn: Option<(String, Vec<CParam>)>,
    tail_entry_used: bool,
    /// A `become` to another function was lowered: the C needs
    /// `__attribute__((musttail))` ([`CFile::needs_musttail`]).
    needs_musttail: bool,
    /// The build's verification level. A function's own `@verify(..)`
    /// can raise it; see `crate::verify`.
    verify_level: crate::verify::VerifyLevel,
    /// Test functions lowered, for the test runner (#190).
    tests: Vec<crate::testrun::TestCase>,
    /// Mangled name -> name of each `test "name" { }` block.
    test_names: HashMap<String, String>,
    /// May proven `@ensures` checks of the function being lowered be
    /// removed? False at V1 (runtime contracts only).
    current_elides_proven: bool,
    pub(crate) keep_checks: bool,
    /// The function being lowered is a prelude function proven when fastC
    /// is built (`@verify(V3)` in the prelude, RFC 0021): every safety and
    /// contract check in it but its `@requires` is left out
    /// ([`crate::prelude::is_proven_by_build`]), unless `keep_checks`.
    current_proven_by_build: bool,
    /// Lowering a named predicate (RFC 0023), whose expression has an
    /// `@assert`-kind obligation that it never traps: once proven, the
    /// expression is lowered without its safety checks.
    /// The function being lowered is `@overflow(wrap)` (RFC 0033): its
    /// unsigned `+ - *` and `-x` wrap instead of trapping.
    current_wraps: bool,
    /// The steps of the function's counted loops (the termination rule,
    /// RFC 0018), which can't overflow: an unsigned one needs no check
    /// (RFC 0033).
    counted_steps: std::collections::HashSet<ast::Span>,
    current_pred: bool,
    /// Does the function being lowered check contracts, `@assert` and
    /// `@invariant` at all? False at V0.
    current_checks_contracts: bool,
    /// J1 source-map plumbing. When both are set, `lower_fn` annotates
    /// each `CFnDef` with the originating `.fc` line + path so the
    /// emitter can produce `#line N "<file>"` preprocessor directives.
    source_text: Option<String>,
    source_file: Option<String>,
    /// Pre-computed byte-offset → 1-based-line table for `source_text`.
    /// Built lazily on the first `set_source` call. Each entry is the
    /// byte offset of a line's first character; binary-search yields
    /// the line for any byte offset in O(log n).
    line_starts: Vec<usize>,
    /// Module files and the prelude, parsed at their own base offsets
    /// (`crate::diag::files`), each with its line-start table, so
    /// `#line` names the file a function or statement came from.
    files: Vec<(crate::diag::files::SourceFile, Vec<usize>)>,
    /// Lexical scopes of the function being lowered, innermost last.
    /// Each block scope records its pending `defer` bodies so every
    /// exit path (fall-through, `return`, `break`, `continue`) can
    /// emit them in LIFO order. Loop and switch entries are markers
    /// that bound how far `break` / `continue` unwind.
    scopes: Vec<Scope>,
    /// Counter for `for`-loop continue labels. Kept apart from
    /// `temp_counter` so adding a label never renumbers temporaries.
    label_counter: usize,
    /// Locals and parameters of the current function whose address is
    /// taken (`addr(x)` / `addrm(x)`). Only these can change across a
    /// call, so only these need capturing to keep left-to-right order.
    addr_taken: HashSet<String>,
    /// Type aliases and refinements (#22), when the driver supplies them.
    refinements: Option<crate::refine::Refinements>,
    /// C name of each function with a refined parameter -> the refined
    /// alias of each parameter. Arguments of direct calls to these are
    /// checked at the call.
    refined_params: HashMap<String, Vec<Option<String>>>,
    /// Mangled names of functions with refined parameters that can be
    /// entered other than by a direct call (see [`Lower::set_refinements`]):
    /// they also check those parameters on entry.
    escaping: HashSet<String>,
    /// Is a C header emitted (every function callable from C)?
    exported: bool,
    /// Are the current function's `ghost let`s kept, because a runtime
    /// check that stays in reads them?
    keep_ghosts: bool,
    /// Recorded flows lowering reached, and the functions it lowered: a
    /// recorded flow of a lowered function that was never reached would
    /// be a flow without a check, so tests assert there is none.
    visited_flows: HashSet<(String, ast::Span)>,
    lowered_fns: HashSet<String>,
    /// Inside a contract clause, `@assert`, `@invariant` or refinement
    /// predicate: safety checks are never removed there (#63, #88), only
    /// in the function's own code, which is what discharge proved.
    spec_depth: usize,
    /// Direct calls to a function whose `@requires` entry check was
    /// removed (#87) that lowering found without a proven call-site
    /// obligation. Always empty unless the planner missed a call; tests
    /// assert that.
    unproven_calls: Vec<String>,
    /// Every `const`, for evaluating initializers with fastC's rules
    /// (#163): integer and `bool` constants are emitted folded.
    const_table: crate::consteval::Table,
    /// What each lowered function's C does that the `@panics(never)`
    /// analysis needs (#179), by mangled name: its trap calls and calls.
    trap_facts: BTreeMap<String, crate::panics::CFacts>,
    /// The function being lowered has an `unsafe` block (#179): its checks
    /// are left out there, so it is trusted rather than checked.
    saw_unsafe: bool,
    /// The static buffer of each `bytes("...")` literal lowered so far.
    byte_buffers: std::cell::RefCell<Vec<CByteBuffer>>,
    /// Every enum, by C name (RFC 0011).
    enum_info: HashMap<String, sumtypes::EnumInfo>,
    /// Module-mangled variant name (`m__E_V`) -> (enum C name, index).
    variant_index: HashMap<String, (String, usize)>,
    /// Constructor C names of the unit variants of enums with payloads: a
    /// use of such a variant is a call (`E_W()`).
    unit_ctors: HashSet<String>,
    /// The array of each `embed(...)` table lowered so far, and its C
    /// name by (embed name, element type), so a table is emitted once.
    tables: std::cell::RefCell<EmbedTables>,
    /// The function whose body is being lowered, which names its
    /// `bytes("...")` buffers, and how many it has named so far. Names
    /// are per function, as temporaries are, so a function's C does not
    /// depend on the functions lowered before it (RFC 0015, #231): a
    /// build replays an unchanged function's C from its record.
    buffer_owner: String,
    buffer_count: std::cell::Cell<usize>,
    /// Buffers named outside any function (constants).
    global_buffer_count: std::cell::Cell<usize>,
    /// The function being lowered used an `embed(...)` table.
    fn_used_table: std::cell::Cell<bool>,
    /// What lowering each function contributed besides its definition,
    /// by the start of its declaration's span ([`FnArtifacts`]).
    artifacts: HashMap<usize, FnArtifacts>,
}

/// What lowering one function contributed to the C file besides its
/// definition: what a build records with its body to replay it
/// ([`crate::db::units::ElidedLowered`]).
#[derive(Debug, Clone, Default)]
pub struct FnArtifacts {
    /// Its mangled name (the key of its trap facts) and C name.
    pub mangled: String,
    pub c_name: String,
    /// The `bytes("...")` buffers its body named.
    pub buffers: Vec<CByteBuffer>,
    /// It lowered a tail call to another function (RFC 0024).
    pub musttail: bool,
    /// It used an `embed(...)` table, which is named program-wide: its C
    /// is not replayed.
    pub table: bool,
}

/// The `embed(...)` tables lowered so far, and each one's C name by
/// (embed name, element type).
type EmbedTables = (Vec<CTable>, HashMap<(String, String), String>);

/// What kind of construct a [`Scope`] entry stands for.
#[derive(Debug)]
enum ScopeKind {
    /// A block holding locals and `defer` bodies.
    Block,
    /// A loop boundary. `continue_label` is set for `for` loops with a
    /// step, where `continue` must jump to the step instead of the top.
    Loop {
        continue_label: Option<String>,
        label_used: bool,
    },
    /// A `switch` boundary: `break` stops unwinding here.
    Switch,
}

#[derive(Debug)]
struct Scope {
    kind: ScopeKind,
    defers: Vec<ast::Block>,
}

impl Scope {
    fn new(kind: ScopeKind) -> Self {
        Self {
            kind,
            defers: Vec::new(),
        }
    }
}

impl Lower {
    pub fn new() -> Self {
        Self {
            temp_counter: 0,
            in_unsafe: false,
            generic_types: BTreeMap::new(),
            extern_names: HashSet::new(),
            variadic_fns: HashSet::new(),
            consts: HashMap::new(),
            fn_param_types: HashMap::new(),
            struct_fields: HashMap::new(),
            expected_ty: None,
            var_types: HashMap::new(),
            module_path: Vec::new(),
            fn_return_types: HashMap::new(),
            current_ensures: Vec::new(),
            current_return_type: None,
            discharge: None,
            current_fn_name: String::new(),
            current_c_fn: None,
            tail_entry_used: false,
            needs_musttail: false,
            verify_level: crate::verify::VerifyLevel::default(),
            tests: Vec::new(),
            test_names: HashMap::new(),
            current_elides_proven: true,
            keep_checks: false,
            current_proven_by_build: false,
            current_wraps: false,
            counted_steps: Default::default(),
            current_pred: false,
            current_checks_contracts: true,
            source_text: None,
            source_file: None,
            line_starts: Vec::new(),
            files: Vec::new(),
            scopes: Vec::new(),
            label_counter: 0,
            addr_taken: HashSet::new(),
            refinements: None,
            refined_params: HashMap::new(),
            escaping: HashSet::new(),
            exported: false,
            keep_ghosts: false,
            visited_flows: HashSet::new(),
            lowered_fns: HashSet::new(),
            spec_depth: 0,
            unproven_calls: Vec::new(),
            trap_facts: BTreeMap::new(),
            saw_unsafe: false,
            const_table: crate::consteval::Table::default(),
            byte_buffers: Default::default(),
            enum_info: HashMap::new(),
            variant_index: HashMap::new(),
            unit_ctors: HashSet::new(),
            tables: Default::default(),
            buffer_owner: String::new(),
            buffer_count: std::cell::Cell::new(0),
            global_buffer_count: std::cell::Cell::new(0),
            fn_used_table: std::cell::Cell::new(false),
            artifacts: HashMap::new(),
        }
    }

    /// What lowering each function contributed besides its definition,
    /// by the start of its declaration ([`FnArtifacts`]).
    pub fn take_artifacts(&mut self) -> HashMap<usize, FnArtifacts> {
        std::mem::take(&mut self.artifacts)
    }

    /// What the C of the function `mangled` (declared at `start`) depends
    /// on beyond its own text and the interfaces it sees: its obligations
    /// as the program-wide passes left them (statuses, levels, entry checks
    /// removed because every caller proves them, #87) and whether it can
    /// be entered other than by a direct call. A build records it with the
    /// function's C, and replays that C only while it is unchanged.
    pub fn lowering_context(&self, mangled: &str, start: usize) -> String {
        use std::hash::{Hash, Hasher};
        // SipHash with fixed keys: the same on every run of one compiler,
        // which is part of every record's key.
        #[allow(deprecated)]
        let mut h = std::hash::SipHasher::new();
        if let Some(r) = self.discharge.as_ref() {
            for o in r.owned_by(mangled) {
                o.kind.hash(&mut h);
                o.index.hash(&mut h);
                o.function.hash(&mut h);
                o.id.hash(&mut h);
                matches!(o.status, crate::discharge::Status::Proven { .. }).hash(&mut h);
                o.level.hash(&mut h);
                o.detail.hash(&mut h);
                (o.span.start as i64 - start as i64).hash(&mut h);
                (o.span.end as i64 - start as i64).hash(&mut h);
                o.prelude_callee.hash(&mut h);
            }
            r.entry_checks_removed_of(mangled).hash(&mut h);
        }
        self.escaping.contains(mangled).hash(&mut h);
        format!("{:016x}", h.finish())
    }

    /// Attach the program's refinements (#22). Every flow of a value into
    /// a refined type gets a runtime check unless discharge proved it:
    /// `let`s, assignments, returns, struct fields, and the arguments of
    /// direct calls. A function with refined parameters also checks them
    /// on entry when it can be entered other than by a direct call: its
    /// name is used as a value (a function pointer), it is `main`, or
    /// `exported` is set (a C header is emitted, so C code may call it).
    pub fn set_refinements(&mut self, refinements: crate::refine::Refinements, exported: bool) {
        self.refinements = Some(refinements);
        self.exported = exported;
    }

    /// The temporaries a refinement check introduces; referenced verbatim.
    const REFINE_TEMP: &'static str = "__fc_rv";

    /// The refined alias `value` flows into in the current function.
    fn flow_alias(&self, value: &ast::Expr) -> Option<String> {
        self.refinements
            .as_ref()?
            .flow(&self.current_fn_name, &value.span())
            .map(|f| f.refinement.clone())
    }

    /// Did discharge prove the obligation of `kind` at `span` in the
    /// current function, and may its check go?
    fn proven_at(&self, kind: crate::discharge::ObligationKind, span: &ast::Span) -> bool {
        if self.current_proven_by_build && kind != crate::discharge::ObligationKind::Requires {
            return true;
        }
        self.current_elides_proven
            && self
                .discharge
                .as_ref()
                .is_some_and(|r| r.is_proven_at(&self.current_fn_name, kind, span))
    }

    /// The report's ID for the obligation of `kind` at `span`, if any.
    fn obligation_id_at(
        &self,
        kind: crate::discharge::ObligationKind,
        span: &ast::Span,
    ) -> Option<String> {
        self.discharge
            .as_ref()?
            .obligation_id_at(&self.current_fn_name, kind, span)
    }

    /// `fc_contract_fail("<message>")`, the message kept to plain ASCII.
    fn fail_stmt(message: String) -> CStmt {
        let message: String = message
            .chars()
            .map(|c| {
                if c.is_ascii() && !c.is_ascii_control() && c != '?' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_contract_fail".to_string())),
            args: vec![CExpr::StringLit(message)],
        })
    }

    /// `if (!(pred[self := value])) fc_contract_fail(...)`, lowered at the
    /// root module (a predicate's constants are already qualified).
    fn refinement_test(&mut self, alias: &str, value: &str, message: String) -> Vec<CStmt> {
        let Some(pred) = self.refinements.as_ref().and_then(|r| r.predicate(alias)) else {
            // A refined alias without a predicate can't happen; fail safe.
            return vec![Self::fail_stmt(message)];
        };
        let at = ast::Expr::Ident {
            name: value.to_string(),
            span: 0..0,
        };
        let cond = crate::refine::substitute_self(&pred, &at);
        let saved = std::mem::take(&mut self.module_path);
        let mut out = Vec::new();
        let c_cond = self.lower_spec_expr(&cond, &mut out);
        self.module_path = saved;
        out.push(CStmt::If {
            cond: CExpr::Unary {
                op: CUnaryOp::Not,
                operand: Box::new(CExpr::Paren(Box::new(c_cond))),
            },
            then: vec![Self::fail_stmt(message)],
            else_: None,
        });
        out
    }

    /// Lower a specification expression (a refinement predicate, an
    /// `@assert` or `@invariant` condition) for its runtime check. Its
    /// arithmetic is always checked, even inside an `unsafe` block: the
    /// check must mean what the proof would have meant.
    fn lower_spec_expr(&mut self, e: &ast::Expr, pre: &mut Vec<CStmt>) -> CExpr {
        let was = std::mem::replace(&mut self.in_unsafe, false);
        let c = self.lower_clause(e, pre);
        self.in_unsafe = was;
        c
    }

    /// Lower a contract clause or other specification expression: every
    /// safety check in it stays, since discharge proves only the
    /// function's own operations.
    fn lower_clause(&mut self, e: &ast::Expr, pre: &mut Vec<CStmt>) -> CExpr {
        self.spec_depth += 1;
        let c = self.lower_expr(e, pre);
        self.spec_depth -= 1;
        c
    }

    /// A direct call to a function whose `@requires` entry check was
    /// removed must have a proven call-site obligation for each removed
    /// clause (#87); record it if not, for the debug assertion in `lower`.
    fn note_call(&mut self, callee: &ast::Expr, span: &ast::Span) {
        let Some(report) = self.discharge.as_ref() else {
            return;
        };
        if report.entry_checks_removed.is_empty() {
            return;
        }
        let name = match callee {
            ast::Expr::Ident { name, .. } if !self.var_types.contains_key(name) => name.clone(),
            ast::Expr::Field { base, field, .. } => match base.as_ref() {
                ast::Expr::Ident { name, .. } => format!("{}::{}", name, field),
                _ => return,
            },
            _ => return,
        };
        let mangled = name.replace("::", "__");
        for idx in report.entry_checks_removed_of(&mangled) {
            if !report.call_site_proven(&self.current_fn_name, span, &mangled, *idx) {
                self.unproven_calls.push(format!(
                    "{} calls {} at {:?} (@requires[{}])",
                    self.current_fn_name, mangled, span, idx
                ));
            }
        }
    }

    /// `slice s` when `base` is the slice named `s` (a local, parameter or
    /// constant), or `bytes N` for the decoded length of a byte literal.
    fn slice_len_detail(&self, base: &ast::Expr) -> Option<String> {
        match base {
            ast::Expr::Ident { name, .. } => Some(format!("slice {}", name)),
            ast::Expr::Bytes { value, .. } => Some(format!("bytes {}", value.len())),
            ast::Expr::Paren { inner, .. } => self.slice_len_detail(inner),
            _ => None,
        }
    }

    /// Did discharge prove that the safety check of `kind` on the
    /// operation at `span` never fires, verified as `detail` (`type i32`,
    /// `len 10`), and may it go (#63, #88)? Never in a specification
    /// expression, and only at V2 and V3.
    fn safety_check_removed(
        &self,
        kind: crate::discharge::ObligationKind,
        span: &ast::Span,
        detail: Option<String>,
    ) -> bool {
        if self.current_proven_by_build && self.spec_depth == 0 && !self.in_unsafe {
            return true;
        }
        let Some(detail) = detail else {
            return false;
        };
        (self.spec_depth == 0 || crate::fault::active("elim-in-spec"))
            && !self.in_unsafe
            && self.current_elides_proven
            && self.discharge.as_ref().is_some_and(|r| {
                r.proven_check(&self.current_fn_name, kind, span)
                    .is_some_and(|o| {
                        o.detail.as_deref() == Some(detail.as_str())
                            || crate::fault::active("elim-detail-ignored")
                    })
            })
    }

    /// Check the flow of `c_value` (the lowered `value`, of C type `ty`)
    /// into refined `alias`: capture it in a temporary, test the
    /// predicate, and return the temporary. The check is left out when
    /// discharge proved it.
    fn refine_flow(
        &mut self,
        alias: &str,
        value: &ast::Expr,
        c_value: CExpr,
        ty: CType,
        pre: &mut Vec<CStmt>,
    ) -> CExpr {
        let span = value.span();
        self.visited_flows
            .insert((self.current_fn_name.clone(), span.clone()));
        if self.proven_at(crate::discharge::ObligationKind::Refinement, &span) {
            return c_value;
        }
        let tmp = format!("{}{}", Self::REFINE_TEMP, self.temp_counter);
        self.temp_counter += 1;
        pre.push(CStmt::VarDecl {
            name: tmp.clone(),
            ty: ty.clone(),
            init: Some(c_value),
        });
        self.var_types.insert(tmp.clone(), ty);
        let display = self
            .refinements
            .as_ref()
            .and_then(|r| r.defs.get(alias))
            .map(|d| d.display.clone())
            .unwrap_or_else(|| alias.to_string());
        let pred = self
            .refinements
            .as_ref()
            .and_then(|r| r.predicate(alias))
            .map(|p| crate::fmt::expr_to_source(&p))
            .unwrap_or_default();
        let id = self
            .obligation_id_at(crate::discharge::ObligationKind::Refinement, &span)
            .map(|id| format!("{}: ", id))
            .unwrap_or_default();
        let message = format!(
            "{}refinement {} ({}) violated by `{}` in {}",
            id,
            display,
            pred,
            crate::fmt::expr_to_source(value),
            self.fn_display(&self.current_fn_name)
        );
        let test = self.refinement_test(alias, &tmp, message);
        pre.extend(test);
        CExpr::Ident(tmp)
    }

    /// Fill [`Lower::refined_params`] and [`Lower::escaping`].
    fn plan_refinements(&mut self, items: &[ast::Item]) {
        let Some(r) = self.refinements.as_ref() else {
            return;
        };
        if r.fns.is_empty() {
            return;
        }
        let values = r.value_names.clone();
        fn walk(this: &mut Lower, items: &[ast::Item], values: &HashSet<String>) {
            for item in items {
                match item {
                    ast::Item::Fn(f) => {
                        let mangled = this.mangle_name(&f.name);
                        let params = this
                            .refinements
                            .as_ref()
                            .and_then(|r| r.fns.get(&mangled))
                            .map(|s| s.params.clone());
                        if let Some(params) = params.filter(|p| p.iter().any(Option::is_some)) {
                            let escapes = this.exported
                                || f.is_export_checked()
                                || (f.name == "main" && this.module_path.is_empty())
                                || values.contains(&f.name);
                            if escapes {
                                this.escaping.insert(mangled);
                            }
                            let c_name = this.c_item_name(&f.name);
                            this.refined_params.insert(c_name, params);
                        }
                    }
                    ast::Item::Mod(m) => {
                        if let Some(body) = &m.body {
                            this.module_path.push(m.name.clone());
                            walk(this, body, values);
                            this.module_path.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(self, items, &values);
    }

    /// Is a check of the `@assert` / `@invariant` kind at `span` kept?
    fn spec_check_kept(&self, kind: crate::discharge::ObligationKind, span: &ast::Span) -> bool {
        use crate::discharge::ObligationKind as K;
        match kind {
            K::InvariantEntry | K::InvariantPreserved => {
                !(self.proven_at(K::InvariantEntry, span)
                    && self.proven_at(K::InvariantPreserved, span))
            }
            other => !self.proven_at(other, span),
        }
    }

    /// The runtime checks of `@invariant` clauses, at a loop's head.
    fn invariant_checks(&mut self, invariants: &[ast::Expr]) -> Vec<CStmt> {
        use crate::discharge::ObligationKind as K;
        let mut out = Vec::new();
        if !self.current_checks_contracts {
            return out;
        }
        for inv in invariants {
            let span = inv.span();
            if !self.spec_check_kept(K::InvariantEntry, &span) {
                continue;
            }
            let id = self
                .obligation_id_at(K::InvariantEntry, &span)
                .map(|id| format!("{}: ", id))
                .unwrap_or_default();
            let message = format!(
                "{}@invariant({}) in {}",
                id,
                crate::fmt::expr_to_source(inv),
                self.fn_display(&self.current_fn_name)
            );
            let c_cond = self.lower_spec_expr(inv, &mut out);
            out.push(CStmt::If {
                cond: CExpr::Unary {
                    op: CUnaryOp::Not,
                    operand: Box::new(CExpr::Paren(Box::new(c_cond))),
                },
                then: vec![Self::fail_stmt(message)],
                else_: None,
            });
        }
        out
    }

    /// Decide whether the current function's ghost code is kept: when a
    /// check that stays in reads a ghost variable.
    fn plan_ghosts(&mut self, body: &ast::Block) {
        use crate::discharge::ObligationKind as K;
        let mut ghosts = HashSet::new();
        let mut specs: Vec<(K, ast::Span, &ast::Expr)> = Vec::new();
        crate::vir::lower::for_each_stmt_in_block(body, &mut |s| match s {
            ast::Stmt::GhostLet { name, .. } => {
                ghosts.insert(name.clone());
            }
            ast::Stmt::Assert { cond, span } => specs.push((K::Assert, span.clone(), cond)),
            ast::Stmt::While { invariants, .. } | ast::Stmt::For { invariants, .. } => {
                for inv in invariants {
                    specs.push((K::InvariantEntry, inv.span(), inv));
                }
            }
            _ => {}
        });
        self.keep_ghosts = !ghosts.is_empty()
            && self.current_checks_contracts
            && specs.iter().any(|(kind, span, e)| {
                self.spec_check_kept(*kind, span) && {
                    let mut reads = false;
                    crate::vir::lower::visit(e, &mut |x| {
                        if let ast::Expr::Ident { name, .. } = x {
                            reads |= ghosts.contains(name);
                        }
                    });
                    reads
                }
            });
    }

    /// J1: attach the original `.fc` source text + filename so the
    /// lower pass can annotate each `CFnDef` with its source line
    /// for the `#line N "<file>"` directives the emitter produces.
    /// Calling sites that don't supply source/file (test harnesses,
    /// internal one-off lowerings) just skip the annotations and
    /// the emitter omits the directives.
    pub fn set_source(&mut self, source: &str, file: &str) {
        self.source_text = Some(source.to_string());
        self.source_file = Some(file.to_string());
        // Pre-build the line-starts table: each entry is the byte
        // offset of a line's first character. Line 1 starts at 0.
        let mut starts = Vec::with_capacity(source.len() / 40 + 1);
        starts.push(0);
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        self.line_starts = starts;
    }

    /// Attach the module and prelude files (see `crate::diag::files`).
    pub fn set_files(&mut self, files: crate::diag::files::SourceFiles) {
        self.files = files
            .iter()
            .map(|f| {
                let starts = std::iter::once(0)
                    .chain(f.text.match_indices('\n').map(|(i, _)| i + 1))
                    .collect();
                (f.clone(), starts)
            })
            .collect();
    }

    /// 1-based line and file name for a byte offset of the merged AST:
    /// in the entry file, a module file or the prelude (#42, #43).
    fn source_pos(&self, offset: usize) -> Option<(u32, String)> {
        if let Some(line) = self.source_line_for(offset) {
            return Some((line, self.source_file.clone()?));
        }
        let (file, starts) = self.files.iter().find(|(f, _)| f.contains(offset))?;
        let rel = offset - file.base;
        if rel >= file.text.len() {
            return None;
        }
        let line = starts.partition_point(|&start| start <= rel);
        Some((line as u32, file.path.clone()))
    }

    /// J1: 1-based source line for a byte offset. Binary-search
    /// against `line_starts` produces the line in O(log n). Returns
    /// `None` when source isn't attached or `offset` falls outside
    /// the source (synthetic spans from desugar / mono).
    fn source_line_for(&self, offset: usize) -> Option<u32> {
        if self.source_text.is_none() || offset >= self.source_text.as_ref()?.len() {
            return None;
        }
        // partition_point returns the first index whose start > offset;
        // the line containing offset is therefore that index - 1.
        let idx = self.line_starts.partition_point(|&start| start <= offset);
        Some(idx as u32)
    }

    /// Attach a stage-2.1 discharge report. The lower pass uses it
    /// to elide `fc_trap` guards for proven `@requires` and
    /// `@ensures` clauses — the only effect on the lowered C is
    /// that the runtime check disappears for proven obligations.
    /// Calling sites that don't supply a report keep the existing
    /// "always emit the trap" behavior (stage-1.5 default).
    pub fn set_discharge(&mut self, report: crate::discharge::DischargeReport) {
        self.discharge = Some(crate::discharge::IndexedReport::new(report));
    }

    /// The report [`Lower::set_discharge`] attached, back (empty if none).
    pub fn take_discharge(&mut self) -> crate::discharge::DischargeReport {
        self.discharge
            .take()
            .map(crate::discharge::IndexedReport::into_report)
            .unwrap_or_default()
    }

    /// The trap facts of every function lowered so far (#179), by mangled
    /// name; see [`crate::panics`].
    pub fn take_trap_facts(&mut self) -> BTreeMap<String, crate::panics::CFacts> {
        std::mem::take(&mut self.trap_facts)
    }

    /// Set the build's verification level. At V0 no contract checks are
    /// emitted; at V1 every check is emitted even when proven; at V2 and
    /// V3 proven checks are removed. A function's `@verify(..)` can raise
    /// the level for that function. Defaults to V2.
    pub fn set_verify_level(&mut self, level: crate::verify::VerifyLevel) {
        self.verify_level = level;
    }

    /// Did discharge prove this clause, and may its check be removed?
    fn elide_check(
        &self,
        fn_name: &str,
        kind: crate::discharge::ObligationKind,
        index: usize,
    ) -> bool {
        if self.current_proven_by_build && kind != crate::discharge::ObligationKind::Requires {
            return true;
        }
        self.current_elides_proven
            && self
                .discharge
                .as_ref()
                .is_some_and(|r| r.is_proven(fn_name, kind, index))
    }

    /// Walk all `Fn` items (top-level + mod-nested) and record each
    /// function's C name -> lowered return and parameter types, plus
    /// every struct's field types. Mirrors the naming that
    /// `lower_items` would later apply.
    fn build_fn_return_types(&mut self, items: &[ast::Item]) {
        fn walk(this: &mut Lower, items: &[ast::Item]) {
            for item in items {
                match item {
                    ast::Item::Fn(f) => {
                        let c_name = this.c_item_name(&f.name);
                        let ret = this.lower_type(&f.return_type);
                        let params = f.params.iter().map(|p| this.lower_type(&p.ty)).collect();
                        this.fn_return_types.insert(c_name.clone(), ret);
                        this.fn_param_types.insert(c_name, params);
                    }
                    ast::Item::Extern(block) => {
                        for ext in &block.items {
                            match ext {
                                ast::ExternItem::Fn(proto) => {
                                    let ret = this.lower_type(&proto.return_type);
                                    let params = proto
                                        .params
                                        .iter()
                                        .map(|p| this.lower_type(&p.ty))
                                        .collect();
                                    this.fn_return_types.insert(proto.name.clone(), ret);
                                    this.fn_param_types.insert(proto.name.clone(), params);
                                    if proto.variadic {
                                        this.variadic_fns.insert(proto.name.clone());
                                    }
                                }
                                ast::ExternItem::Struct(sd) => {
                                    let fields = sd
                                        .fields
                                        .iter()
                                        .map(|f| (c_field_name(&f.name), this.lower_type(&f.ty)))
                                        .collect();
                                    this.struct_fields.insert(sd.name.clone(), fields);
                                }
                                _ => {}
                            }
                        }
                    }
                    ast::Item::Struct(sd) => {
                        let c_name = this.c_item_name(&sd.name);
                        let fields = sd
                            .fields
                            .iter()
                            .map(|f| (c_field_name(&f.name), this.lower_type(&f.ty)))
                            .collect();
                        this.struct_fields.insert(c_name, fields);
                    }
                    ast::Item::Mod(m) => {
                        if let Some(body) = &m.body {
                            this.module_path.push(m.name.clone());
                            walk(this, body);
                            this.module_path.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(self, items);
    }

    /// Get the current mangled prefix from the module path
    fn mangle_prefix(&self) -> String {
        if self.module_path.is_empty() {
            String::new()
        } else {
            format!("{}__", self.module_path.join("__"))
        }
    }

    /// `fc_contract_fail("PO-...: @requires(x > 0) in f")`: the runtime check
    /// for a contract clause that was not proven. The message names
    /// the clause and the function, so a failure is not a silent abort.
    fn contract_fail_stmt(
        &self,
        kind: crate::discharge::ObligationKind,
        mangled_fn: &str,
        cond: &ast::Expr,
    ) -> CStmt {
        // The same stable ID `fastc prove` reports for this clause. It
        // is keyed by the source-level (module-mangled) name, never the
        // C name from `c_names`, so the two always agree.
        let id = crate::discharge::obligation_id(mangled_fn, kind, cond);
        let label = match kind {
            crate::discharge::ObligationKind::Ensures => "ensures",
            _ => "requires",
        };
        let message = format!(
            "{}: @{}({}) in {}",
            id,
            label,
            crate::fmt::expr_to_source(cond),
            self.fn_display(mangled_fn)
        );
        // Keep the C string literal plain ASCII; `?` is avoided so no
        // trigraph can form under -std=c11.
        let message: String = message
            .chars()
            .map(|c| {
                if c.is_ascii() && !c.is_ascii_control() && c != '?' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_contract_fail".to_string())),
            args: vec![CExpr::StringLit(message)],
        })
    }

    /// Mangle a name with the current module path
    fn mangle_name(&self, name: &str) -> String {
        let prefix = self.mangle_prefix();
        if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}{}", prefix, name)
        }
    }

    /// C name of an item declared in the current module: module-mangled,
    /// then kept clear of C keywords / library names (issue #57).
    fn c_item_name(&self, name: &str) -> String {
        c_global_name(&self.mangle_name(name))
    }

    /// Record every `const` item (top-level and mod-nested) and every
    /// name that belongs to C (`extern "C"` items, `opaque` types).
    fn collect_consts_and_externs(&mut self, items: &[ast::Item]) {
        for item in items {
            match item {
                ast::Item::Const(c) => {
                    let key = self.mangle_name(&c.name);
                    let info = ConstInfo {
                        c_name: c_global_name(&key),
                        ty: self.lower_type(&c.ty),
                        value: c.value.clone(),
                        module_path: self.module_path.clone(),
                        exported: self.module_path.is_empty() && self.in_entry_file(&c.span),
                    };
                    self.consts.insert(key, info);
                }
                ast::Item::Opaque(o) => {
                    self.extern_names.insert(o.name.clone());
                }
                ast::Item::Extern(block) => {
                    for ext in &block.items {
                        let name = match ext {
                            ast::ExternItem::Fn(f) => &f.name,
                            ast::ExternItem::Struct(s) => &s.name,
                            ast::ExternItem::Enum(e) => &e.name,
                            ast::ExternItem::Opaque(o) => &o.name,
                        };
                        self.extern_names.insert(name.clone());
                    }
                }
                ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        self.module_path.push(m.name.clone());
                        self.collect_consts_and_externs(body);
                        self.module_path.pop();
                    }
                }
                _ => {}
            }
        }
    }

    /// Find the `const` a (possibly `::`-qualified) name refers to from
    /// inside module `path`, walking outwards to the root like the
    /// resolver's scope chain.
    fn lookup_const(&self, name: &str, path: &[String]) -> Option<&ConstInfo> {
        if name.contains("::") {
            return self.consts.get(&name.replace("::", "__"));
        }
        for depth in (0..=path.len()).rev() {
            let key = if depth == 0 {
                name.to_string()
            } else {
                format!("{}__{}", path[..depth].join("__"), name)
            };
            if let Some(info) = self.consts.get(&key) {
                return Some(info);
            }
        }
        None
    }

    /// Lower every `const` to a C declaration. Initializers are fully
    /// folded (references to other consts are replaced by their values)
    /// so each one is a C constant expression whatever order the consts
    /// were declared in, and in whichever module.
    fn lower_consts(&self) -> Vec<CConst> {
        // In name order: lowering a constant may name a static buffer
        // (`fc_bytes_N`, `fc_embed_N`), and the numbering must not depend
        // on the hash map's order.
        let mut infos: Vec<&ConstInfo> = self.consts.values().collect();
        infos.sort_by(|a, b| a.c_name.cmp(&b.c_name));
        infos
            .into_iter()
            .map(|info| CConst {
                name: info.c_name.clone(),
                ty: info.ty.clone(),
                value: self.lower_const_expr_in(&info.value, &info.ty, &info.module_path, 0),
                exported: info.exported,
            })
            .collect()
    }

    /// Resolve an identifier to its emitted C name.
    ///
    /// Name resolution itself happened in the resolver: by the time the
    /// AST reaches lowering, every reference to a module item carries
    /// the canonical path the resolver bound it to (`str::byte_at`,
    /// `base32::std_alphabet`), and a bare name is a local or a root
    /// item. Lowering never re-resolves a bare name against another
    /// module's items (issues #114, #118).
    ///
    /// Order:
    ///   1. Local bindings (parameters + `let`s recorded in `var_types`).
    ///   2. Consts, through the module scope chain.
    ///   3. Qualified names (`::`-containing): rewrite to the
    ///      mod-prefixed C name by replacing every `::` with `__`.
    ///   4. Otherwise the name is a root item and passes through.
    ///
    /// Locals pass through [`c_local_name`]; consts resolve through the
    /// module scope chain; everything else that fastC defines goes
    /// through [`c_global_name`] so it can't collide with a C library
    /// name. `extern "C"` names are C's own and pass through unchanged.
    fn resolve_ident(&self, name: &str) -> String {
        if name == ENSURES_RESULT || name.starts_with(Self::REFINE_TEMP) {
            // Compiler-generated captures (an `@ensures` return value, a
            // value under a refinement check); declared verbatim, so
            // referenced verbatim.
            return name.to_string();
        }
        if self.var_types.contains_key(name) {
            return c_local_name(name);
        }
        if let Some(info) = self.lookup_const(name, &self.module_path) {
            return info.c_name.clone();
        }
        if name.contains("::") {
            return c_global_name(&name.replace("::", "__"));
        }
        if self.extern_names.contains(name) {
            return name.to_string();
        }
        c_global_name(name)
    }

    /// Check if an expression has side effects (requires evaluation order)
    fn has_side_effects(&self, expr: &ast::Expr) -> bool {
        match expr {
            ast::Expr::Call { .. } => true,
            ast::Expr::Binary { lhs, rhs, .. } => {
                self.has_side_effects(lhs) || self.has_side_effects(rhs)
            }
            ast::Expr::Unary { operand, .. } => self.has_side_effects(operand),
            ast::Expr::Paren { inner, .. } => self.has_side_effects(inner),
            ast::Expr::Field { base, .. } => self.has_side_effects(base),
            ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. } => {
                self.has_side_effects(operand)
            }
            ast::Expr::Deref { operand, .. } => self.has_side_effects(operand),
            ast::Expr::At { base, index, .. } => {
                self.has_side_effects(base) || self.has_side_effects(index)
            }
            ast::Expr::Cast { expr, .. } => self.has_side_effects(expr),
            ast::Expr::SizeOf { .. } => false,
            ast::Expr::Some { value, .. } => self.has_side_effects(value),
            ast::Expr::Ok { value, .. } => self.has_side_effects(value),
            ast::Expr::Err { value, .. } => self.has_side_effects(value),
            ast::Expr::StructLit { fields, .. } => {
                fields.iter().any(|f| self.has_side_effects(&f.value))
            }
            ast::Expr::Is { value, .. } | ast::Expr::IsVariant { value, .. } => {
                self.has_side_effects(value)
            }
            ast::Expr::FloatFn { value, .. } => self.has_side_effects(value),
            ast::Expr::UnwrapOr { value, default, .. } => {
                self.has_side_effects(value) || self.has_side_effects(default)
            }
            ast::Expr::SubSlice { base, lo, hi, .. } => {
                self.has_side_effects(base)
                    || self.has_side_effects(lo)
                    || self.has_side_effects(hi)
            }
            // Lowered into a fresh temporary, its elements' calls first,
            // in order: the value itself is a plain name.
            ast::Expr::ArrayLit { .. } => false,
            ast::Expr::IntFn { args, .. } => args.iter().any(|a| self.has_side_effects(a)),
            _ => false,
        }
    }

    /// True when no call can change the value of `expr`: literals, and
    /// locals whose address is never taken in the current function
    /// (and expressions built only from those). Such an operand can be
    /// left in place even when a later operand calls a function.
    fn is_stable(&self, expr: &ast::Expr) -> bool {
        match expr {
            ast::Expr::IntLit { .. }
            | ast::Expr::FloatLit { .. }
            | ast::Expr::BoolLit { .. }
            | ast::Expr::CStr { .. }
            | ast::Expr::Bytes { .. }
            | ast::Expr::SizeOf { .. }
            | ast::Expr::None { .. }
            | ast::Expr::Null { .. } => true,
            ast::Expr::Ident { name, .. } => !self.addr_taken.contains(name),
            ast::Expr::Paren { inner, .. } => self.is_stable(inner),
            ast::Expr::Cast { expr, .. } => self.is_stable(expr),
            ast::Expr::Unary { operand, .. } => self.is_stable(operand),
            ast::Expr::Binary { lhs, rhs, .. } => self.is_stable(lhs) && self.is_stable(rhs),
            ast::Expr::Field { base, .. } => self.is_stable(base),
            ast::Expr::IntFn { args, .. } => args.iter().all(|a| self.is_stable(a)),
            // The address of a local never changes.
            ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. } => {
                matches!(**operand, ast::Expr::Ident { .. })
            }
            _ => false,
        }
    }

    /// Lower `lhs` then `rhs`, keeping fastC's left-to-right order (see
    /// [`Lower::sequence_operands`]).
    fn lower_operand_pair(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        pre_stmts: &mut Vec<CStmt>,
    ) -> (CExpr, CExpr) {
        let mut lhs_pre = Vec::new();
        let c_lhs = self.lower_expr(lhs, &mut lhs_pre);
        let mut rhs_pre = Vec::new();
        let c_rhs = self.lower_expr(rhs, &mut rhs_pre);
        let mut out = self
            .sequence_operands(
                vec![(lhs, c_lhs, lhs_pre), (rhs, c_rhs, rhs_pre)],
                pre_stmts,
            )
            .into_iter();
        let c_lhs = out.next().unwrap();
        let c_rhs = out.next().unwrap();
        (c_lhs, c_rhs)
    }

    /// `lhs << rhs` / `lhs >> rhs` (#149). In safe code a count outside
    /// `[0, width)` traps (C leaves it undefined), and so does a signed
    /// `<<` whose value `lhs * 2^rhs` doesn't fit the type, like any other
    /// signed overflow; that shift is then done in the unsigned type of the
    /// same width, where C defines it. A `u8` / `u16` `<<` wraps at its
    /// width. `>>` of a negative value is arithmetic (implementation-defined
    /// in C; GCC and Clang shift in the sign bit).
    ///
    /// The typechecker gives both operands one type; when lowering knows
    /// neither (#163), the runtime's `fc_shl` / `fc_shr` check and shift by
    /// the value's C type. When discharge proved the checks never fire, at
    /// V2 and V3, they go (#163), and the shift itself is unchanged.
    fn lower_shift(
        &mut self,
        op: ast::BinOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: &ast::Span,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        let ty = match self.infer_expr_type(lhs) {
            CType::Void => self.infer_expr_type(rhs),
            t => t,
        };
        let (mut c_lhs, mut c_rhs) = self.lower_operand_pair(lhs, rhs, pre_stmts);
        let c_op = self.lower_binop(op);
        if matches!(ty, CType::Void) {
            let f = if op == ast::BinOp::Shl {
                "fc_shl"
            } else {
                "fc_shr"
            };
            return CExpr::Call {
                func: Box::new(CExpr::Ident(f.to_string())),
                args: vec![c_lhs, c_rhs],
            };
        }
        let Some(width) = int_width(&ty) else {
            return narrow_arith(c_op, c_lhs, c_rhs, &ty);
        };
        let proven = self.safety_check_removed(
            crate::discharge::ObligationKind::Shift,
            span,
            vir_type_name(&ty),
        );
        let signed = Self::is_signed_integer(&ty);
        let bin = |op: CBinOp, l: CExpr, r: CExpr| CExpr::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        };
        // A literal count below 8 fits every width: no count check.
        let count_ok = proven
            || crate::typecheck::literal_value(strip_casts(rhs))
                .is_some_and(|n| (0..8).contains(&n));
        let overflow_check = signed && op == ast::BinOp::Shl;
        if overflow_check && self.has_side_effects(lhs) {
            c_lhs = self.capture_value(lhs, c_lhs, Some(ty.clone()), pre_stmts);
        }
        if (!count_ok || overflow_check) && self.has_side_effects(rhs) {
            c_rhs = self.capture_value(rhs, c_rhs, Some(ty.clone()), pre_stmts);
        }
        if !count_ok {
            let too_big = bin(CBinOp::Ge, c_rhs.clone(), width);
            let cond = if signed {
                let negative = bin(CBinOp::Lt, c_rhs.clone(), CExpr::IntLit("0".to_string()));
                bin(CBinOp::Or, negative, too_big)
            } else {
                too_big
            };
            pre_stmts.push(checks::trap_if(cond));
        }
        if !overflow_check {
            return narrow_arith(c_op, c_lhs, c_rhs, &ty);
        }
        let (Some(max), Some(uty)) = (int_max(&ty), unsigned_of(&ty)) else {
            return narrow_arith(c_op, c_lhs, c_rhs, &ty);
        };
        // `lhs * 2^rhs` fits iff `-(MAX >> rhs) - 1 <= lhs <= MAX >> rhs`.
        let limit = || bin(CBinOp::Shr, max.clone(), c_rhs.clone());
        let low = bin(
            CBinOp::Sub,
            CExpr::Unary {
                op: CUnaryOp::Neg,
                operand: Box::new(limit()),
            },
            CExpr::IntLit("1".to_string()),
        );
        if !proven {
            pre_stmts.push(checks::trap_if(bin(
                CBinOp::Or,
                bin(CBinOp::Gt, c_lhs.clone(), limit()),
                bin(CBinOp::Lt, c_lhs.clone(), low),
            )));
        }
        let shifted = bin(
            CBinOp::Shl,
            CExpr::Cast {
                ty: uty,
                expr: Box::new(c_lhs),
            },
            c_rhs,
        );
        CExpr::Cast {
            ty,
            expr: Box::new(shifted),
        }
    }

    /// Combine operands that one C expression will evaluate together
    /// (binary operands, call arguments, struct literal fields), each
    /// lowered with its own pre-statements, so that they still run left
    /// to right (#58). C leaves the order of operands, arguments and
    /// initializers unspecified, so an operand is moved into a
    /// temporary, in order, when it could observe or be observed by a
    /// later one:
    ///
    /// - it reads memory a call may change (it is not
    ///   [stable](Lower::is_stable)) and a later operand calls a
    ///   function, inline or in its hoisted pre-statements; or
    /// - it calls a function inline and a later operand is not stable
    ///   (that includes a later call).
    ///
    /// Each operand's pre-statements are appended to `pre_stmts` in
    /// operand order, after the captures of the operands before it.
    fn sequence_operands(
        &mut self,
        operands: Vec<(&ast::Expr, CExpr, Vec<CStmt>)>,
        pre_stmts: &mut Vec<CStmt>,
    ) -> Vec<CExpr> {
        let facts: Vec<(bool, bool, bool)> = operands
            .iter()
            .map(|(e, c, pre)| {
                let inline_call = expr_calls_user_fn(c);
                let calls = inline_call || stmts_call_user_fn(pre);
                (self.is_stable(e) && !inline_call, inline_call, calls)
            })
            .collect();
        let mut out = Vec::with_capacity(operands.len());
        for (i, (e, c, pre)) in operands.into_iter().enumerate() {
            pre_stmts.extend(pre);
            let (stable, inline_call, _) = facts[i];
            let later = &facts[i + 1..];
            let must_capture = (!stable && later.iter().any(|&(_, _, calls)| calls))
                || (inline_call && later.iter().any(|&(stable, _, _)| !stable));
            out.push(if must_capture {
                self.capture_value(e, c, None, pre_stmts)
            } else {
                c
            });
        }
        out
    }

    /// Store an already-lowered operand in a fresh temporary so that
    /// operands lowered after it (and their hoisted pre-statements)
    /// cannot run first or change its value. Returns `c` unchanged when
    /// that is unnecessary (`expr` is stable, or `c` already is a
    /// temporary) or impossible (the type is unknown, or an array).
    fn capture_operand(&mut self, expr: &ast::Expr, c: CExpr, pre_stmts: &mut Vec<CStmt>) -> CExpr {
        if self.is_stable(expr) {
            return c;
        }
        self.capture_value(expr, c, None, pre_stmts)
    }

    /// Store `c` (the lowering of `expr`) in a fresh temporary unless it
    /// already is a literal or temporary. `fallback` types the
    /// temporary when `expr`'s type cannot be inferred.
    fn capture_value(
        &mut self,
        expr: &ast::Expr,
        c: CExpr,
        fallback: Option<CType>,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        match &c {
            CExpr::IntLit(_) | CExpr::FloatLit(_) | CExpr::BoolLit(_) => return c,
            CExpr::Ident(name) if name.starts_with("__tmp") => return c,
            _ => {}
        }
        let ty = match (self.infer_expr_type(expr), fallback) {
            (CType::Void, Some(f)) => f,
            (ty, _) => ty,
        };
        if matches!(ty, CType::Void | CType::Array(..)) {
            return c;
        }
        let tmp = self.fresh_temp();
        pre_stmts.push(CStmt::VarDecl {
            name: tmp.clone(),
            ty,
            init: Some(c),
        });
        CExpr::Ident(tmp)
    }

    /// Infer the type of an expression (simple inference for lowering)
    fn infer_expr_type(&self, expr: &ast::Expr) -> CType {
        match expr {
            ast::Expr::IntLit { .. } => CType::Int32, // Default to i32 for int literals
            ast::Expr::FloatLit { .. } => CType::Double, // Default to f64 for float literals
            ast::Expr::BoolLit { .. } => CType::Bool,
            ast::Expr::Cast { ty, .. } => self.lower_type(ty),
            ast::Expr::SizeOf { .. } => CType::SizeT,
            ast::Expr::Paren { inner, .. } => self.infer_expr_type(inner),
            ast::Expr::Unary { operand, .. } => self.infer_expr_type(operand),
            ast::Expr::Binary { op, lhs, rhs, .. } => {
                // Comparison and logical operators return bool
                match op {
                    ast::BinOp::Eq
                    | ast::BinOp::Ne
                    | ast::BinOp::Lt
                    | ast::BinOp::Le
                    | ast::BinOp::Gt
                    | ast::BinOp::Ge
                    | ast::BinOp::And
                    | ast::BinOp::Or => CType::Bool,
                    // Arithmetic operators return the type of their
                    // operands, which the typechecker made equal: the
                    // right one's when the left one's is unknown here (a
                    // method call's result).
                    _ => match self.infer_expr_type(lhs) {
                        CType::Void => self.infer_expr_type(rhs),
                        ty => ty,
                    },
                }
            }
            ast::Expr::Ident { name, .. } => {
                // Look up the variable type from our tracking map, then
                // the const table.
                if let Some(ty) = self.var_types.get(name) {
                    return ty.clone();
                }
                if let Some((enum_c, _)) = self.variant_of(name) {
                    return CType::Named(enum_c);
                }
                self.lookup_const(name, &self.module_path)
                    .map(|c| c.ty.clone())
                    .unwrap_or(CType::Void)
            }
            ast::Expr::Field { base, field, .. } => {
                // A `Str`'s length (RFC 0017): `s.data.len`.
                if field == "len" && self.container_kind(base) == Some(true) {
                    return CType::SizeT;
                }
                let struct_name = match self.infer_expr_type(base) {
                    CType::Named(n) => n,
                    // A slice's length (#155).
                    CType::Slice(_) if field == "len" => return CType::SizeT,
                    CType::Ptr(inner) | CType::ConstPtr(inner) => match *inner {
                        CType::Named(n) => n,
                        CType::Slice(_) if field == "len" => return CType::SizeT,
                        _ => return CType::Void,
                    },
                    _ => return CType::Void,
                };
                let c_field = c_field_name(field);
                self.struct_fields
                    .get(&struct_name)
                    .and_then(|fields| fields.iter().find(|(n, _)| *n == c_field))
                    .map(|(_, ty)| ty.clone())
                    .unwrap_or(CType::Void)
            }
            ast::Expr::StructLit { name, .. } => CType::Named(self.resolve_ident(name)),
            ast::Expr::None { ty, .. } => CType::Opt(Box::new(self.lower_type(ty))),
            ast::Expr::Null { ty, .. } => self.lower_type(ty),
            ast::Expr::Some { value, .. } => CType::Opt(Box::new(self.infer_expr_type(value))),
            // The other side is unknown without context; a `void` field
            // is left out of the struct.
            ast::Expr::Ok { value, .. } => {
                CType::Res(Box::new(self.infer_expr_type(value)), Box::new(CType::Void))
            }
            ast::Expr::Err { value, .. } => {
                CType::Res(Box::new(CType::Void), Box::new(self.infer_expr_type(value)))
            }
            ast::Expr::Is { .. } | ast::Expr::IsVariant { .. } => CType::Bool,
            ast::Expr::FloatFn { .. } => CType::Bool,
            ast::Expr::IntFn {
                op: ast::IntFn::BitCast(ty),
                ..
            } => self.lower_type(ty),
            ast::Expr::IntFn { args, .. } => self.infer_expr_type(&args[0]),
            ast::Expr::UnwrapOr { value, .. } => match self.infer_expr_type(value) {
                CType::Opt(inner) | CType::Res(inner, _) => *inner,
                _ => CType::Void,
            },
            ast::Expr::CStr { .. } => CType::ConstPtr(Box::new(CType::UInt8)),
            ast::Expr::Bytes { .. } => CType::Slice(Box::new(CType::UInt8)),
            ast::Expr::Call { callee, .. } => {
                // Look up the callee's return type from the pre-built
                // map. The map is keyed by the *mangled* name, so we
                // resolve the callee to its C name first.
                if let ast::Expr::Ident { name, .. } = callee.as_ref() {
                    let resolved = self.resolve_ident(name);
                    if let Some(ty) = self.fn_return_types.get(&resolved) {
                        return ty.clone();
                    }
                    // Special case retained for the older opt-example
                    // helpers — kept to avoid breaking existing tests.
                    if name == "get_some" || name == "get_none" {
                        return CType::Opt(Box::new(CType::Int32));
                    }
                    CType::Void
                } else {
                    CType::Void
                }
            }
            // Index through pointer/slice/array peels off the element
            // type. Needed so `some(at(buf, i))` infers `opt(T)` and the
            // emitter typedef doesn't degenerate to `opt(void)`.
            // An element of a `Vec` / `Str` in a clause (RFC 0017).
            ast::Expr::At { base, .. }
                if self.spec_depth > 0 && self.container_kind(base).is_some() =>
            {
                match self.container_kind(base) {
                    Some(true) => CType::UInt8,
                    _ => match self.infer_expr_type(&field_of(base, "data")) {
                        CType::Ptr(inner) | CType::ConstPtr(inner) => *inner,
                        _ => CType::Void,
                    },
                }
            }
            ast::Expr::At { base, .. } => match self.infer_expr_type(base) {
                CType::Ptr(inner)
                | CType::ConstPtr(inner)
                | CType::Slice(inner)
                | CType::Array(inner, _) => *inner,
                _ => CType::Void,
            },
            // `at(s, lo..hi)` (RFC 0022): a slice of the elements.
            ast::Expr::SubSlice { base, .. } => match self.infer_expr_type(base) {
                CType::Slice(inner) | CType::Array(inner, _) => CType::Slice(inner),
                _ => CType::Void,
            },
            // `[a, b]` / `[v; N]` (RFC 0022): typechecking made every
            // element the element type (literals are cast to it).
            ast::Expr::ArrayLit { elems, count, .. } => {
                let elem = elems
                    .first()
                    .map_or(CType::Void, |e| self.infer_expr_type(e));
                let n = match count {
                    Some(n) => self.eval_const_size(n),
                    None => elems.len(),
                };
                CType::Array(Box::new(elem), n)
            }
            ast::Expr::Deref { operand, .. } => match self.infer_expr_type(operand) {
                CType::Ptr(inner) | CType::ConstPtr(inner) => *inner,
                _ => CType::Void,
            },
            ast::Expr::Addr { operand, .. } => {
                CType::ConstPtr(Box::new(self.infer_expr_type(operand)))
            }
            ast::Expr::AddrM { operand, .. } => CType::Ptr(Box::new(self.infer_expr_type(operand))),
            ast::Expr::Quant { .. } => CType::Bool,
            // For other expressions, we'd need full type checking - default to Void
            _ => CType::Void,
        }
    }

    /// Lower a FastC file to a C file
    pub fn lower(&mut self, file: &ast::File) -> CFile {
        let mut c_file = CFile::new();

        // Add standard includes
        c_file.includes.push("<stdint.h>".to_string());
        c_file.includes.push("<stddef.h>".to_string());
        c_file.includes.push("<stdbool.h>".to_string());
        c_file.includes.push("\"fastc_runtime.h\"".to_string());

        self.collect_consts_and_externs(&file.items);
        self.collect_enums(&file.items);
        self.const_table = crate::consteval::Table::new(&file.items);

        // Pre-walk every function declaration to collect return types,
        // keyed by the mangled C name. The call-site temp generator
        // needs this so `let __tmp0 = some_fn(...);` declares __tmp0
        // with the right type instead of falling back to int32_t.
        self.build_fn_return_types(&file.items);
        self.plan_refinements(&file.items);

        self.lower_items(&file.items, &mut c_file);
        c_file.consts = self.lower_consts();
        c_file.byte_buffers = self.byte_buffers.take();
        c_file.tables = self.tables.take().0;
        c_file.needs_musttail = self.needs_musttail;
        // Only the prelude functions the program reaches are emitted
        // (#43); this also drops the opt/res typedefs only they used.
        prune::prune_unreachable_prelude(&mut c_file);
        if let Some(r) = &self.refinements {
            // A `defer` body is emitted at each exit of its scope, and a
            // defer with no exit after it is never emitted at all.
            let missed: Vec<&(String, ast::Span)> = r
                .flows
                .iter()
                .filter(|(k, f)| {
                    !f.in_defer
                        && self.lowered_fns.contains(&k.0)
                        && !self.visited_flows.contains(*k)
                })
                .map(|(k, _)| k)
                .collect();
            debug_assert!(
                missed.is_empty(),
                "internal: refinement flows without a check: {:?}",
                missed
            );
        }
        debug_assert!(
            self.unproven_calls.is_empty(),
            "internal: calls to a function whose entry check was removed, without a proof: {:?}",
            self.unproven_calls
        );

        // Topologically order type_defs so a struct that holds another
        // struct as a direct (non-pointer) field is emitted *after* its
        // dependency. Within each dependency tier, sort by name for
        // determinism. The previous unconditional name-sort broke
        // `struct Str { data: Vec_u8 }` because alphabetical order puts
        // Str before Vec_u8, but C requires the field type to be
        // declared first.
        // Generate the structs for opt/res/slice instantiations used in
        // the file, then sort everything together: `opt(Point)` must come
        // after `Point`, and a user struct holding `opt(i32)` after it.
        self.generate_opt_res_typedefs(&mut c_file);
        topo_sort_typedefs(&mut c_file.type_defs);

        c_file
    }

    /// How a runtime-check message names a function: `mod::f`, or
    /// `test "name"` for a `test "name" { }` block (#190).
    fn fn_display(&self, mangled: &str) -> String {
        match self.test_names.get(mangled) {
            Some(name) => format!("test \"{name}\""),
            None => mangled.replace("__", "::"),
        }
    }

    /// Record a test function for the test runner (#190).
    fn record_test(&mut self, f: &ast::FnDecl, c_name: &str) {
        let function = if self.module_path.is_empty() {
            f.name.clone()
        } else {
            format!("{}::{}", self.module_path.join("::"), f.name)
        };
        let name = f.test_name.clone().unwrap_or_else(|| function.clone());
        let (line, file) = self.source_pos(f.span.start).unwrap_or((0, String::new()));
        self.tests.push(crate::testrun::TestCase {
            name,
            function,
            c_name: c_name.to_string(),
            domains: f.test_domains.clone(),
            file,
            line,
        });
    }

    /// The test functions lowered so far, in source order (#190).
    pub fn take_tests(&mut self) -> Vec<crate::testrun::TestCase> {
        std::mem::take(&mut self.tests)
    }

    /// Lower a list of items, handling modules recursively
    fn lower_items(&mut self, items: &[ast::Item], c_file: &mut CFile) {
        for item in items {
            match item {
                ast::Item::Fn(fn_decl) => {
                    let def = match crate::db::units::elided_lowering(fn_decl.span.start) {
                        Some(rec) => self.lower_fn_replayed(fn_decl, &rec),
                        None => self.lower_fn(fn_decl),
                    };
                    if fn_decl.is_test_entry() {
                        self.record_test(fn_decl, &def.name);
                    }
                    c_file.fn_defs.push(def);
                }
                ast::Item::Struct(struct_decl) => {
                    let decl = self.lower_struct(struct_decl);
                    if struct_decl.span.start >= crate::diag::files::PRELUDE_BASE {
                        c_file.shared_types.insert(decl_name(&decl).to_string());
                    }
                    c_file.type_defs.push(decl);
                }
                ast::Item::Enum(enum_decl)
                    if enum_decl.variants.iter().any(|v| v.fields.is_some()) =>
                {
                    let first = c_file.type_defs.len();
                    self.lower_data_enum(enum_decl, c_file);
                    // A prelude enum's tag type and tagged union are shared
                    // like its structs (#307).
                    if enum_decl.span.start >= crate::diag::files::PRELUDE_BASE {
                        for d in &c_file.type_defs[first..] {
                            c_file.shared_types.insert(decl_name(d).to_string());
                        }
                    }
                }
                ast::Item::Enum(enum_decl) => {
                    let decl = self.lower_enum(enum_decl);
                    if enum_decl.span.start >= crate::diag::files::PRELUDE_BASE {
                        c_file.shared_types.insert(decl_name(&decl).to_string());
                    }
                    c_file.type_defs.push(decl);
                }
                ast::Item::Mod(mod_decl) => {
                    // Push module name for name mangling
                    self.module_path.push(mod_decl.name.clone());
                    if let Some(body) = &mod_decl.body {
                        self.lower_items(body, c_file);
                    }
                    self.module_path.pop();
                }
                ast::Item::Opaque(o) => self.lower_foreign_opaque(&o.name, c_file),
                ast::Item::Extern(block) => {
                    for ext in &block.items {
                        match ext {
                            ast::ExternItem::Fn(proto) => {
                                if !c_names::is_declared_by_headers(&proto.name) {
                                    let params = proto
                                        .params
                                        .iter()
                                        .map(|p| CParam {
                                            name: c_local_name(&p.name),
                                            ty: self.lower_type(&p.ty),
                                        })
                                        .collect();
                                    c_file.fn_protos.push(CFnProto {
                                        name: proto.name.clone(),
                                        params,
                                        variadic: proto.variadic,
                                        return_type: self.lower_type(&proto.return_type),
                                    });
                                }
                            }
                            ast::ExternItem::Opaque(o) => {
                                self.lower_foreign_opaque(&o.name, c_file)
                            }
                            ast::ExternItem::Struct(sd) => {
                                if !c_names::is_declared_by_headers(&sd.name) {
                                    let decl = self.lower_struct_as(sd, sd.name.clone());
                                    c_file.type_defs.push(decl);
                                }
                            }
                            ast::ExternItem::Enum(ed) => {
                                if !c_names::is_declared_by_headers(&ed.name) {
                                    let decl = self.lower_enum_as(ed, ed.name.clone());
                                    c_file.type_defs.push(decl);
                                }
                            }
                        }
                    }
                }
                // Use declarations and consts are handled elsewhere
                _ => {}
            }
        }
    }

    /// Generate the struct definitions for every `slice(T)`, `opt(T)`
    /// and `res(T, E)` instantiation the file mentions.
    ///
    /// Each instantiation is tracked as its full `CType` (keyed by the
    /// emitted struct name), not as a name string to be re-parsed later:
    /// round-tripping through names is what used to turn
    /// `res(i32, MathError)` into a struct with fields `int32 ok;
    /// t_MathError err;` (split at the first `_`). The generated structs
    /// are appended to `type_defs`; the caller topologically sorts the
    /// whole list so `opt(Point)` lands after `Point` and
    /// `opt(res(i32, E))` after `res(i32, E)`.
    fn generate_opt_res_typedefs(&mut self, c_file: &mut CFile) {
        self.collect_types_from_file(c_file);

        // `fc_slice_<prim>` for the scalar primitives already lives in
        // fastc_runtime.h; redefining it would be a C error.
        const RUNTIME_SLICES: &[&str] = &[
            "uint8_t", "int8_t", "uint16_t", "int16_t", "uint32_t", "int32_t", "uint64_t",
            "int64_t", "float", "double",
        ];

        let generics = std::mem::take(&mut self.generic_types);
        for (name, ty) in &generics {
            let fields = match ty {
                CType::Slice(inner) => {
                    if RUNTIME_SLICES.contains(&Self::c_type_to_name(inner).as_str()) {
                        continue;
                    }
                    vec![
                        CField {
                            name: "data".to_string(),
                            ty: CType::Ptr(inner.clone()),
                        },
                        CField {
                            name: "len".to_string(),
                            ty: CType::SizeT,
                        },
                    ]
                }
                CType::Opt(inner) => vec![
                    CField {
                        name: "has_value".to_string(),
                        ty: CType::Bool,
                    },
                    CField {
                        name: "value".to_string(),
                        ty: (**inner).clone(),
                    },
                ],
                CType::Res(ok_ty, err_ty) => vec![
                    CField {
                        name: "is_ok".to_string(),
                        ty: CType::Bool,
                    },
                    CField {
                        name: "ok".to_string(),
                        ty: (**ok_ty).clone(),
                    },
                    CField {
                        name: "err".to_string(),
                        ty: (**err_ty).clone(),
                    },
                ],
                _ => continue,
            };
            // A `void` payload can only come from an `ok(x)` / `err(e)`
            // whose other side the context doesn't fix (`discard(ok(1))`);
            // the typechecker rejects `void` payloads in written types.
            // There's nothing to store, so leave the field out rather
            // than emit an incomplete-type member.
            let fields = fields
                .into_iter()
                .filter(|f| !matches!(f.ty, CType::Void))
                .collect();
            c_file.shared_types.insert(name.clone());
            c_file.type_defs.push(CDecl::Struct {
                name: name.clone(),
                fields,
            });
        }
        self.generic_types = generics;
    }

    /// Collect all slice/opt/res instantiations used in the file
    fn collect_types_from_file(&mut self, c_file: &CFile) {
        // Constants are lowered after the functions; their types (a
        // `slice(Rec)` table, RFC 0026) need their definitions too.
        let const_types: Vec<CType> = self.consts.values().map(|c| c.ty.clone()).collect();
        for t in &const_types {
            self.collect_types_from_type(t);
        }
        for decl in &c_file.type_defs {
            if let CDecl::Struct { fields, .. } = decl {
                for field in fields {
                    self.collect_types_from_type(&field.ty);
                }
            }
            if let CDecl::TaggedUnion { members, .. } = decl {
                for t in members.iter().flat_map(|(_, p)| p) {
                    self.collect_types_from_type(t);
                }
            }
        }
        for fn_def in &c_file.fn_defs {
            self.collect_types_from_type(&fn_def.return_type);
            for param in &fn_def.params {
                self.collect_types_from_type(&param.ty);
            }
            for stmt in &fn_def.body {
                self.collect_types_from_stmt(stmt);
            }
        }
    }

    fn collect_types_from_stmt(&mut self, stmt: &CStmt) {
        match stmt {
            CStmt::VarDecl { ty, init, .. } => {
                self.collect_types_from_type(ty);
                if let Some(expr) = init {
                    self.collect_types_from_expr(expr);
                }
            }
            CStmt::Assign { lhs, rhs, .. } => {
                self.collect_types_from_expr(lhs);
                self.collect_types_from_expr(rhs);
            }
            CStmt::If {
                cond, then, else_, ..
            } => {
                self.collect_types_from_expr(cond);
                for s in then {
                    self.collect_types_from_stmt(s);
                }
                if let Some(else_stmts) = else_ {
                    for s in else_stmts {
                        self.collect_types_from_stmt(s);
                    }
                }
            }
            CStmt::While { cond, body, .. } => {
                self.collect_types_from_expr(cond);
                for s in body {
                    self.collect_types_from_stmt(s);
                }
            }
            CStmt::For {
                init,
                cond,
                step,
                body,
                ..
            } => {
                if let Some(init_stmt) = init {
                    self.collect_types_from_stmt(init_stmt);
                }
                if let Some(c) = cond {
                    self.collect_types_from_expr(c);
                }
                if let Some(s) = step {
                    self.collect_types_from_expr(s);
                }
                for s in body {
                    self.collect_types_from_stmt(s);
                }
            }
            CStmt::Return(Some(expr)) => {
                self.collect_types_from_expr(expr);
            }
            CStmt::Expr(expr) => {
                self.collect_types_from_expr(expr);
            }
            CStmt::Block(stmts) => {
                for s in stmts {
                    self.collect_types_from_stmt(s);
                }
            }
            CStmt::Switch {
                expr,
                cases,
                default,
            } => {
                self.collect_types_from_expr(expr);
                for (value, body) in cases {
                    self.collect_types_from_expr(value);
                    for s in body {
                        self.collect_types_from_stmt(s);
                    }
                }
                if let Some(body) = default {
                    for s in body {
                        self.collect_types_from_stmt(s);
                    }
                }
            }
            CStmt::Verbatim(v) => {
                for (name, ty) in &v.generics {
                    self.generic_types
                        .entry(name.clone())
                        .or_insert_with(|| ty.clone());
                }
            }
            _ => {}
        }
    }

    /// The `slice` / `opt` / `res` instances a body names, by struct name,
    /// as [`Lower::generate_opt_res_typedefs`] collects them: what a
    /// [`Verbatim`] body records for it.
    pub(crate) fn body_generics(body: &[CStmt]) -> Vec<(String, CType)> {
        let mut l = Lower::new();
        for s in body {
            l.collect_types_from_stmt(s);
        }
        l.generic_types.into_iter().collect()
    }

    fn collect_types_from_expr(&mut self, expr: &CExpr) {
        match expr {
            CExpr::Binary { lhs, rhs, .. } => {
                self.collect_types_from_expr(lhs);
                self.collect_types_from_expr(rhs);
            }
            CExpr::Unary { operand, .. } => {
                self.collect_types_from_expr(operand);
            }
            CExpr::Call { func, args, .. } => {
                self.collect_types_from_expr(func);
                for arg in args {
                    self.collect_types_from_expr(arg);
                }
            }
            CExpr::Field { base, .. } => {
                self.collect_types_from_expr(base);
            }
            CExpr::Deref(inner) | CExpr::AddrOf(inner) | CExpr::Paren(inner) => {
                self.collect_types_from_expr(inner);
            }
            CExpr::Index { base, index, .. } => {
                self.collect_types_from_expr(base);
                self.collect_types_from_expr(index);
            }
            CExpr::Cast { ty, expr, .. } => {
                self.collect_types_from_type(ty);
                self.collect_types_from_expr(expr);
            }
            CExpr::SizeOf(ty) => self.collect_types_from_type(ty),
            CExpr::Compound { ty, fields, .. } => {
                self.collect_types_from_type(ty);
                for (_, val) in fields {
                    self.collect_types_from_expr(val);
                }
            }
            CExpr::InitList(items) => {
                for val in items {
                    self.collect_types_from_expr(val);
                }
            }
            _ => {}
        }
    }

    fn collect_types_from_type(&mut self, ty: &CType) {
        if let Some(name) = generic_struct_name(ty) {
            self.generic_types.entry(name).or_insert_with(|| ty.clone());
        }
        match ty {
            CType::Opt(inner)
            | CType::Slice(inner)
            | CType::Ptr(inner)
            | CType::ConstPtr(inner)
            | CType::Array(inner, _) => self.collect_types_from_type(inner),
            CType::Res(ok_ty, err_ty) => {
                self.collect_types_from_type(ok_ty);
                self.collect_types_from_type(err_ty);
            }
            CType::FnPtr { params, ret } => {
                for p in params {
                    self.collect_types_from_type(p);
                }
                self.collect_types_from_type(ret);
            }
            _ => {}
        }
    }

    /// Get a C type name string for typedef naming
    pub(crate) fn c_type_to_name(ty: &CType) -> String {
        match ty {
            CType::Void => "void".to_string(),
            CType::Bool => "bool".to_string(),
            CType::Int8 => "int8_t".to_string(),
            CType::Int16 => "int16_t".to_string(),
            CType::Int32 => "int32_t".to_string(),
            CType::Int64 => "int64_t".to_string(),
            CType::UInt8 => "uint8_t".to_string(),
            CType::UInt16 => "uint16_t".to_string(),
            CType::UInt32 => "uint32_t".to_string(),
            CType::UInt64 => "uint64_t".to_string(),
            // The IEEE types (RFC 0020) share the C types, and so the
            // generic instantiations, of `f32` / `f64`.
            CType::Float | CType::FloatIeee => "float".to_string(),
            CType::Double | CType::DoubleIeee => "double".to_string(),
            CType::SizeT => "size_t".to_string(),
            CType::PtrDiffT => "ptrdiff_t".to_string(),
            CType::Ptr(inner) => format!("ptr_{}", Self::c_type_to_name(inner)),
            CType::ConstPtr(inner) => format!("cptr_{}", Self::c_type_to_name(inner)),
            CType::Named(n) => n.clone(),
            CType::Slice(inner) => format!("slice_{}", Self::c_type_to_name(inner)),
            CType::Opt(inner) => format!("opt_{}", Self::c_type_to_name(inner)),
            CType::Res(ok, err) => format!(
                "res_{}_{}",
                Self::c_type_to_name(ok),
                Self::c_type_to_name(err)
            ),
            CType::Array(inner, size) => format!("arr{}_{}", size, Self::c_type_to_name(inner)),
            CType::FnPtr { params, ret } => {
                let arg_part = if params.is_empty() {
                    "void".to_string()
                } else {
                    params
                        .iter()
                        .map(Self::c_type_to_name)
                        .collect::<Vec<_>>()
                        .join("_")
                };
                format!("fc_fn_{}_to_{}", arg_part, Self::c_type_to_name(ret))
            }
        }
    }

    /// The definition of `fn_decl`, whose body is elided, with the body an
    /// earlier build lowered for it ([`crate::db::units::ElidedLowered`]):
    /// the signature is lowered as always, the body and what it
    /// contributed to the file (buffers, trap facts, a tail call) come from
    /// the record. When the function's lowering context
    /// ([`Lower::lowering_context`]) is not the recorded one, the record
    /// does not hold and the build runs again without records.
    fn lower_fn_replayed(
        &mut self,
        fn_decl: &ast::FnDecl,
        rec: &crate::db::units::ElidedLowered,
    ) -> CFnDef {
        let mut def = self.lower_fn_header(fn_decl);
        self.byte_buffers
            .borrow_mut()
            .extend(rec.buffers.iter().cloned());
        self.needs_musttail |= rec.musttail;
        def.body = vec![CStmt::Verbatim(rec.body.clone())];
        let mangled = self.mangle_name(&fn_decl.name);
        let mut facts = rec.facts.clone();
        facts.span = fn_decl.span.clone();
        facts.c_name = def.name.clone();
        if self.lowering_context(&mangled, fn_decl.span.start) != rec.context {
            crate::db::units::mark_stale();
        }
        self.trap_facts.insert(mangled, facts);
        def
    }

    /// The parameters of `fn_decl` as C parameters, and the copies into
    /// locals that its array parameters need on entry (#153).
    fn lower_params(&mut self, fn_decl: &ast::FnDecl) -> (Vec<CParam>, Vec<CStmt>) {
        // C passes an array parameter as a pointer to the caller's array;
        // fastC passes it by value. Such a parameter arrives as
        // `fc_arg_<name>` and is copied into a local array `<name>` on
        // entry, so writes stay local and `addr(name)` is a pointer to an
        // array, not to a pointer (#153).
        let mut array_param_copies: Vec<CStmt> = Vec::new();
        let params: Vec<CParam> = fn_decl
            .params
            .iter()
            .map(|p| {
                let ty = self.lower_type(&p.ty);
                self.var_types.insert(p.name.clone(), ty.clone());
                let name = c_local_name(&p.name);
                if matches!(ty, CType::Array(..)) {
                    let arg = format!("fc_arg_{name}");
                    array_param_copies.push(CStmt::VarDecl {
                        name: name.clone(),
                        ty: ty.clone(),
                        init: None,
                    });
                    array_param_copies.push(array_copy(
                        CExpr::Ident(name),
                        CExpr::Ident(arg.clone()),
                        &ty,
                    ));
                    return CParam { name: arg, ty };
                }
                CParam { name, ty }
            })
            .collect();
        (params, array_param_copies)
    }

    /// The C name of `fn_decl`: `main` at the root stays `main`.
    fn fn_c_name(&self, fn_decl: &ast::FnDecl) -> String {
        if fn_decl.name == "main" && self.module_path.is_empty() {
            "main".to_string()
        } else {
            self.c_item_name(&fn_decl.name)
        }
    }

    /// The preconditions an `@export_checked` function checks on entry,
    /// for its header comment (RFC 0024); empty for any other.
    fn checked_entry(fn_decl: &ast::FnDecl) -> Vec<String> {
        if fn_decl.is_export_checked() {
            fn_decl
                .requires
                .iter()
                .map(crate::fmt::expr_to_source)
                .collect()
        } else {
            Vec::new()
        }
    }

    /// [`Lower::lower_fn`]'s definition of `fn_decl` without a body: what
    /// a body replayed from a record ([`Verbatim`]) goes into.
    fn lower_fn_header(&mut self, fn_decl: &ast::FnDecl) -> CFnDef {
        self.var_types.clear();
        let (params, _) = self.lower_params(fn_decl);
        let (source_line, source_file) = match self.source_pos(fn_decl.span.start) {
            Some((line, file)) => (Some(line), Some(file)),
            None => (None, None),
        };
        CFnDef {
            name: self.fn_c_name(fn_decl),
            params,
            return_type: self.lower_type(&fn_decl.return_type),
            body: Vec::new(),
            source_line,
            source_file,
            exported: self.is_exported(fn_decl),
            checked_entry: Self::checked_entry(fn_decl),
        }
    }

    fn lower_fn(&mut self, fn_decl: &ast::FnDecl) -> CFnDef {
        // Temporaries, labels and buffers are numbered per function, so a
        // function's C depends on nothing lowered before it (RFC 0015).
        self.temp_counter = 0;
        self.label_counter = 0;
        self.buffer_owner = self.mangle_name(&fn_decl.name);
        self.buffer_count.set(0);
        self.fn_used_table.set(false);
        let buffers_before = self.byte_buffers.borrow().len();
        let musttail_before = std::mem::replace(&mut self.needs_musttail, false);
        // Clear variable types from previous function
        self.var_types.clear();
        self.addr_taken.clear();
        collect_addr_taken_block(&fn_decl.body, &mut self.addr_taken);
        let prev_scopes = std::mem::take(&mut self.scopes);

        // Register parameter types (array parameters are copied on entry).
        let (params, mut array_param_copies) = self.lower_params(fn_decl);
        let own_c_name = self.fn_c_name(fn_decl);
        let prev_c_fn = self.current_c_fn.replace((own_c_name, params.clone()));
        let prev_tail_entry = std::mem::replace(&mut self.tail_entry_used, false);

        // Stash the function's @ensures clauses + return type so
        // every Return statement inside the body can inject the
        // postcondition checks. Cleared on exit so siblings can't
        // see this function's clauses.
        let prev_ensures = std::mem::take(&mut self.current_ensures);
        let prev_ret = self.current_return_type.take();
        let prev_fn_name = std::mem::take(&mut self.current_fn_name);
        let prev_elides = self.current_elides_proven;
        let prev_proven_by_build = self.current_proven_by_build;
        // `--keep-checks` keeps their checks too, like every proven one
        // (#335).
        self.current_proven_by_build =
            crate::prelude::is_proven_by_build(fn_decl) && !self.keep_checks;
        let prev_pred = std::mem::replace(&mut self.current_pred, fn_decl.is_pred());
        let prev_wraps = std::mem::replace(&mut self.current_wraps, fn_decl.wraps_unsigned());
        let prev_steps = std::mem::replace(
            &mut self.counted_steps,
            crate::discharge::termination::counted_step_spans(fn_decl),
        );
        let mut level = fn_decl
            .verify
            .map_or(self.verify_level, |v| v.max(self.verify_level));
        // The prelude's `@requires` guard memory (`vec::get`'s index is
        // below the length, #197): they are checked at every level, V0
        // included (#217).
        if fn_decl.span.start >= crate::diag::files::PRELUDE_BASE
            && level == crate::verify::VerifyLevel::V0
        {
            level = crate::verify::VerifyLevel::V1;
        }
        self.current_elides_proven = !self.keep_checks
            && (level.elides_proven()
                || (crate::fault::active("elim-at-v1") && level == crate::verify::VerifyLevel::V1));
        // V0: contracts unchecked, so no clause is lowered at all.
        self.current_ensures = if level.checks_contracts() {
            fn_decl.ensures.clone()
        } else {
            Vec::new()
        };
        self.current_return_type = Some(self.lower_type(&fn_decl.return_type));
        self.current_fn_name = self.mangle_name(&fn_decl.name);
        if let (true, Some(name)) = (fn_decl.is_test_block(), &fn_decl.test_name) {
            self.test_names
                .insert(self.current_fn_name.clone(), name.clone());
        }
        self.lowered_fns.insert(self.current_fn_name.clone());
        let prev_checks = self.current_checks_contracts;
        self.current_checks_contracts = level.checks_contracts();
        let prev_ghosts = self.keep_ghosts;
        self.plan_ghosts(&fn_decl.body);

        // A function that can be entered other than by a direct call
        // checks its refined parameters on entry, at every level: callers
        // the compiler can't see are not checked at the call (#22).
        let mut entry_checks = Vec::new();
        if self.escaping.contains(&self.current_fn_name) {
            let params = self
                .refinements
                .as_ref()
                .and_then(|r| r.fns.get(&self.current_fn_name))
                .map(|s| s.params.clone())
                .unwrap_or_default();
            for (p, alias) in fn_decl.params.iter().zip(params) {
                let Some(alias) = alias else { continue };
                let display = self
                    .refinements
                    .as_ref()
                    .and_then(|r| r.defs.get(&alias))
                    .map(|d| d.display.clone())
                    .unwrap_or_else(|| alias.clone());
                let message = format!(
                    "refinement {} violated by parameter `{}` on entry to {}",
                    display,
                    p.name,
                    self.fn_display(&self.current_fn_name)
                );
                let test = self.refinement_test(&alias, &p.name, message);
                entry_checks.extend(test);
            }
        }

        // Lower the body, then prepend `@requires(cond)` checks as
        // runtime asserts: `if (!cond) { fc_trap(); }`. Order is
        // preserved so the first declared requires checks first.
        let prev_saw_unsafe = std::mem::replace(&mut self.saw_unsafe, false);
        let mut body = self.lower_block(&fn_decl.body);
        let saw_unsafe = std::mem::replace(&mut self.saw_unsafe, prev_saw_unsafe);
        // The body proper, before the entry checks are put in front of it.
        let mut facts = crate::panics::CFacts {
            unsafe_code: fn_decl.is_unsafe || saw_unsafe,
            span: fn_decl.span.clone(),
            never: matches!(fn_decl.panics, Some(ast::PanicsAnnot::Never)),
            elides_proven: level.elides_proven(),
            entry_checks: !fn_decl.requires.is_empty(),
            // Proven, whether or not `--keep-checks` kept its checks.
            proven_by_build: crate::prelude::is_proven_by_build(fn_decl),
            // Tests stay at V2 unless they declare a level (#190), as in
            // `verify::cap_test_levels`.
            program_level: (fn_decl.span.start < crate::diag::files::PRELUDE_BASE).then(|| {
                if fn_decl.is_test && fn_decl.verify.is_none() {
                    level.min(crate::verify::VerifyLevel::V2)
                } else {
                    level
                }
            }),
            ..Default::default()
        };
        facts.scan(&body);
        let facts_key = self.current_fn_name.clone();

        // Restore caller's ensures state for any later sibling fn.
        self.scopes = prev_scopes;
        self.current_ensures = prev_ensures;
        self.current_return_type = prev_ret;
        self.current_fn_name = prev_fn_name;

        // `@export_checked` (RFC 0024): a host can call the function with
        // any arguments, so its `@requires` are checked on entry at every
        // level, V0 included, and no call-site proof removes them.
        let export_checked = fn_decl.is_export_checked();
        if !fn_decl.requires.is_empty() && (level.checks_contracts() || export_checked) {
            let mut prologue: Vec<CStmt> = Vec::with_capacity(fn_decl.requires.len() * 2);
            // Walk in reverse so when we prepend each clause to the
            // prologue, earlier-declared clauses still execute first.
            // The original (forward) index is what the discharge
            // report keyed on, so we recover it from the reverse index.
            let count = fn_decl.requires.len();
            for (rev_idx, cond) in fn_decl.requires.iter().rev().enumerate() {
                let original_idx = count - 1 - rev_idx;

                // Stage 2.1: elide the runtime trap when the discharge
                // pass proved this obligation statically, or (#87) every
                // call site proves it and nothing else can enter.
                let mangled = self.mangle_name(&fn_decl.name);
                if self.elide_check(
                    &mangled,
                    crate::discharge::ObligationKind::Requires,
                    original_idx,
                ) || (self.current_elides_proven
                    && !(export_checked && !crate::fault::active("export-checked-entry-removed"))
                    && self
                        .discharge
                        .as_ref()
                        .is_some_and(|r| r.entry_check_removed(&mangled, original_idx)))
                {
                    continue;
                }

                let mut pre: Vec<CStmt> = Vec::new();
                let c_cond = self.lower_clause(cond, &mut pre);
                // Pre-stmts (e.g. temps) come first, then the actual check.
                let negated = CExpr::Unary {
                    op: CUnaryOp::Not,
                    operand: Box::new(c_cond),
                };
                let check = CStmt::If {
                    cond: negated,
                    then: vec![self.contract_fail_stmt(
                        crate::discharge::ObligationKind::Requires,
                        &self.mangle_name(&fn_decl.name),
                        cond,
                    )],
                    else_: None,
                };
                // Insert this clause at the front so earlier clauses
                // stay earlier when we reverse the iteration order.
                let mut combined = pre;
                combined.push(check);
                combined.extend(prologue);
                prologue = combined;
            }
            prologue.extend(body);
            body = prologue;
        }
        let entry_checks_empty = entry_checks.is_empty();
        if !entry_checks.is_empty() {
            entry_checks.extend(body);
            body = entry_checks;
        }
        if !array_param_copies.is_empty() {
            array_param_copies.extend(body);
            body = array_param_copies;
        }
        self.current_elides_proven = prev_elides;
        self.current_proven_by_build = prev_proven_by_build;
        self.current_pred = prev_pred;
        self.current_wraps = prev_wraps;
        self.counted_steps = prev_steps;
        self.current_checks_contracts = prev_checks;
        self.keep_ghosts = prev_ghosts;
        // A self tail call (`become`, RFC 0024) jumps back here, before
        // the entry checks, as a call would run them. The body goes in a
        // block: a C11 label must be followed by a statement.
        self.current_c_fn = prev_c_fn;
        if std::mem::replace(&mut self.tail_entry_used, prev_tail_entry) {
            body = vec![CStmt::Label(TAIL_ENTRY.to_string()), CStmt::Block(body)];
        }

        // Mangle function name, except `main` in root scope
        let c_name = self.fn_c_name(fn_decl);

        // J1: stash the source line + file. Synthetic functions
        // (closure lambdas with span 0..0, generated drop / clone
        // glue from desugar) get `None` and the emitter skips the
        // `#line` directive — anything that's not a meaningful
        // user source position shouldn't lie about one.
        let (source_line, source_file) = match self.source_pos(fn_decl.span.start) {
            Some((line, file)) => (Some(line), Some(file)),
            None => (None, None),
        };

        unused::mark_unused_locals(&mut body);
        unused::mark_unused_params(&params, &mut body);

        // A non-void function whose body can fall off the end (e.g. an
        // exhaustive `switch` over an enum with a `return` in every case)
        // is accepted by fastC but is `-Wreturn-type` in C, and undefined
        // behaviour if it ever happened. End such bodies with a trap so
        // the C is well-formed and the impossible path fails loudly.
        let returns_value = !matches!(self.lower_type(&fn_decl.return_type), CType::Void);
        let ends_in_return = ends_in_return(&body);
        if returns_value && !ends_in_return {
            body.push(CStmt::Expr(CExpr::Call {
                func: Box::new(CExpr::Ident("fc_trap".to_string())),
                args: Vec::new(),
            }));
            // A body that returns on every path never gets there.
            if !always_returns(&fn_decl.body.stmts) {
                facts.traps.push(crate::panics::FALLS_OFF_END.to_string());
            }
        }
        facts.entry_checks |= !entry_checks_empty;
        facts.stack_limit = fn_decl.stack_limit();
        facts.c_name = c_name.clone();
        facts.user = !fn_decl.span.is_empty()
            && source_file
                .as_deref()
                .is_some_and(|f| f != crate::diag::files::PRELUDE_FILE);
        self.artifacts.insert(
            fn_decl.span.start,
            FnArtifacts {
                mangled: facts_key.clone(),
                c_name: c_name.clone(),
                buffers: self.byte_buffers.borrow()[buffers_before..].to_vec(),
                musttail: self.needs_musttail,
                table: self.fn_used_table.get(),
            },
        );
        self.needs_musttail |= musttail_before;
        self.buffer_owner.clear();
        self.trap_facts.insert(facts_key, facts);

        let exported = self.is_exported(fn_decl);
        CFnDef {
            name: c_name,
            params,
            return_type: self.lower_type(&fn_decl.return_type),
            body,
            source_line,
            source_file,
            exported,
            checked_entry: Self::checked_entry(fn_decl),
        }
    }

    /// Is `span` in the file being compiled (not a module file, a
    /// dependency or the prelude)? Every file is placed at its own base
    /// offset, and the entry file's is 0. Without the source (a caller
    /// that never set it), everything counts as the entry file's.
    fn in_entry_file(&self, span: &ast::Span) -> bool {
        match &self.source_text {
            Some(src) => !span.is_empty() && span.start < src.len(),
            None => span.start < crate::diag::files::PRELUDE_BASE,
        }
    }

    /// Does `f` keep external linkage ([`CFnDef::exported`], #307)?
    fn is_exported(&self, f: &ast::FnDecl) -> bool {
        if !self.module_path.is_empty() {
            return false;
        }
        if f.name == "main" {
            return true;
        }
        f.is_pub
            && !f.name.starts_with(ast::LAMBDA_PREFIX)
            && !f.is_test_entry()
            && self.in_entry_file(&f.span)
    }

    /// `extern "C"` declarations and `opaque` types name things that live
    /// in C. Names the C library headers already declare (`malloc`,
    /// `FILE`) and the runtime's `fc_` helpers are left to those headers;
    /// anything else (a third-party library's functions and handle
    /// types) gets a prototype / forward typedef so the generated C
    /// doesn't depend on implicit declarations.
    fn lower_foreign_opaque(&mut self, name: &str, c_file: &mut CFile) {
        if !c_names::is_declared_by_headers(name) {
            c_file.forward_decls.push(CDecl::Typedef {
                name: name.to_string(),
                ty: CType::Named(format!("struct {}", name)),
            });
        }
    }

    fn lower_struct(&mut self, struct_decl: &ast::StructDecl) -> CDecl {
        let c_name = self.c_item_name(&struct_decl.name);
        self.lower_struct_as(struct_decl, c_name)
    }

    fn lower_struct_as(&mut self, struct_decl: &ast::StructDecl, c_name: String) -> CDecl {
        let fields: Vec<CField> = struct_decl
            .fields
            .iter()
            .map(|f| CField {
                name: c_field_name(&f.name),
                ty: self.lower_type(&f.ty),
            })
            .collect();

        CDecl::Struct {
            name: c_name,
            fields,
        }
    }

    fn lower_enum(&mut self, enum_decl: &ast::EnumDecl) -> CDecl {
        let mangled_name = self.mangle_name(&enum_decl.name);
        self.lower_enum_as(enum_decl, mangled_name)
    }

    /// Lower an enum whose fastC-level (module-mangled) name is
    /// `mangled_name`. Variants are `<mangled_name>_<Variant>`, which is
    /// how source code spells them.
    fn lower_enum_as(&mut self, enum_decl: &ast::EnumDecl, mangled_name: String) -> CDecl {
        let c_name = if self.extern_names.contains(&mangled_name) {
            mangled_name.clone()
        } else {
            c_global_name(&mangled_name)
        };

        // Check if any variant has associated data
        let has_data = enum_decl.variants.iter().any(|v| v.fields.is_some());

        if has_data {
            // Tagged enum with associated data - lower to struct with tag + union
            let mut fields = vec![CField {
                name: "tag".to_string(),
                ty: CType::Int32,
            }];

            // Add a field for each variant's data
            for variant in &enum_decl.variants {
                if let Some(variant_fields) = &variant.fields
                    && let Some(ty) = variant_fields.first()
                {
                    fields.push(CField {
                        name: format!("{}_data", variant.name.to_lowercase()),
                        ty: self.lower_type(ty),
                    });
                }
            }

            CDecl::Struct {
                name: c_name,
                fields,
            }
        } else {
            // Simple enum with no associated data - lower to C enum
            let variants: Vec<String> = enum_decl
                .variants
                .iter()
                .map(|v| c_global_name(&format!("{}_{}", mangled_name, v.name)))
                .collect();

            CDecl::Enum {
                name: c_name,
                variants,
            }
        }
    }

    fn lower_block(&mut self, block: &ast::Block) -> Vec<CStmt> {
        self.lower_stmts_scoped(&block.stmts, true)
    }

    /// Lower a statement list as one block scope. `with_marks` adds the
    /// J2 `#line` marks (switch case bodies historically omit them).
    /// When the scope registered `defer` bodies and control can fall
    /// off its end, they are emitted there in LIFO order.
    fn lower_stmts_scoped(&mut self, list: &[ast::Stmt], with_marks: bool) -> Vec<CStmt> {
        self.scopes.push(Scope::new(ScopeKind::Block));
        let mut stmts = Vec::new();
        for stmt in list {
            // J2: prepend a SourceMark so gdb / lldb breakpoints land
            // on the originating `.fc` line for this statement instead
            // of the lowered C position. Skipped when the source isn't
            // attached (test harness) or when the stmt's span is
            // synthetic (desugar / mono insertions with span 0..0).
            if with_marks && let Some(mark) = self.source_mark_for_stmt(stmt) {
                stmts.push(mark);
            }
            stmts.extend(self.lower_stmt(stmt));
        }
        let scope = self.scopes.pop().expect("scope stack underflow");
        if !scope.defers.is_empty() && !ends_with_jump(&stmts) {
            for body in scope.defers.iter().rev() {
                stmts.push(CStmt::Block(self.lower_block(body)));
            }
        }
        stmts
    }

    /// Defer bodies to run when leaving scopes, innermost first and
    /// LIFO within each scope. Unwinding stops at the first scope for
    /// which `stop` returns true (that scope's own defers excluded;
    /// boundary markers never hold defers).
    fn pending_defers(&self, stop: impl Fn(&ScopeKind) -> bool) -> Vec<ast::Block> {
        let mut out = Vec::new();
        for scope in self.scopes.iter().rev() {
            if stop(&scope.kind) {
                break;
            }
            out.extend(scope.defers.iter().rev().cloned());
        }
        out
    }

    /// Lower defer bodies (from [`Self::pending_defers`]) into C blocks.
    fn lower_defers(&mut self, defers: &[ast::Block]) -> Vec<CStmt> {
        defers
            .iter()
            .map(|b| CStmt::Block(self.lower_block(b)))
            .collect()
    }

    /// Lower a loop body inside a loop boundary marker. Returns the
    /// body and whether a `continue` used the loop's continue label.
    fn lower_loop_body(
        &mut self,
        body: &ast::Block,
        continue_label: Option<String>,
    ) -> (Vec<CStmt>, bool) {
        self.scopes.push(Scope::new(ScopeKind::Loop {
            continue_label,
            label_used: false,
        }));
        let c_body = self.lower_block(body);
        let used = match self.scopes.pop() {
            Some(Scope {
                kind: ScopeKind::Loop { label_used, .. },
                ..
            }) => label_used,
            _ => false,
        };
        (c_body, used)
    }

    /// J2: build a `CStmt::SourceMark` for a top-level statement if
    /// we have both the source/file attached and a non-synthetic span.
    /// Returns `None` for synthetic statements (the desugar pass
    /// emits some `Stmt::Let` / `Stmt::Expr` with span `0..0` that
    /// would otherwise produce a misleading `#line 1` directive).
    fn source_mark_for_stmt(&self, stmt: &ast::Stmt) -> Option<CStmt> {
        let span = stmt_span(stmt);
        if span.start == 0 && span.end == 0 {
            return None;
        }
        let (line, file) = self.source_pos(span.start)?;
        Some(CStmt::SourceMark { line, file })
    }

    fn lower_stmt(&mut self, stmt: &ast::Stmt) -> Vec<CStmt> {
        match stmt {
            ast::Stmt::GhostLet { .. } if !self.keep_ghosts => Vec::new(),
            ast::Stmt::Let { name, ty, init, .. } | ast::Stmt::GhostLet { name, ty, init, .. } => {
                let mut pre_stmts = Vec::new();
                let c_ty = self.lower_type(ty);
                // Lower the initializer before the binding is in scope
                // (`let x = x + 1` reads the outer `x`), against the
                // declared type.
                let mut c_init = self.lower_expr_expecting(init, &c_ty, &mut pre_stmts);
                if let Some(alias) = self.flow_alias(init) {
                    c_init = self.refine_flow(&alias, init, c_init, c_ty.clone(), &mut pre_stmts);
                }
                // Track the variable type for inference
                self.var_types.insert(name.clone(), c_ty.clone());
                // C can't initialize an array from another array: declare
                // it, then copy (#153).
                if matches!(c_ty, CType::Array(..)) {
                    let copy = array_copy(CExpr::Ident(c_local_name(name)), c_init, &c_ty);
                    pre_stmts.push(CStmt::VarDecl {
                        name: c_local_name(name),
                        ty: c_ty,
                        init: None,
                    });
                    pre_stmts.push(copy);
                    return pre_stmts;
                }
                pre_stmts.push(CStmt::VarDecl {
                    name: c_local_name(name),
                    ty: c_ty,
                    init: Some(c_init),
                });
                pre_stmts
            }
            ast::Stmt::Assign { lhs, rhs, .. } => {
                let mut pre_stmts = Vec::new();
                let lhs_ty = self.infer_expr_type(lhs);
                let mut c_lhs = self.lower_expr(lhs, &mut pre_stmts);
                let mut rhs_pre = Vec::new();
                let mut c_rhs = self.lower_expr_expecting(rhs, &lhs_ty, &mut rhs_pre);
                if let Some(alias) = self.flow_alias(rhs) {
                    c_rhs = self.refine_flow(&alias, rhs, c_rhs, lhs_ty.clone(), &mut rhs_pre);
                }
                // `at(buf, i) = g(f(...))`: the call hoisted out of the
                // right-hand side must not run before the index is read.
                // A call left inside the target can also mutate a value
                // the RHS reads. Sequence that call before any RHS checks.
                if (stmts_call_user_fn(&rhs_pre) || expr_calls_user_fn(&c_lhs))
                    && let ast::Expr::At { base, index, span } = lhs
                    && !self.is_stable(index)
                {
                    let ty = self.infer_expr_type(index);
                    if !matches!(ty, CType::Void | CType::Array(..)) {
                        pre_stmts.clear();
                        let c_index = self.lower_expr(index, &mut pre_stmts);
                        let tmp = match c_index {
                            CExpr::Ident(name) if name.starts_with("__tmp") => name,
                            c_index => {
                                let tmp = self.fresh_temp();
                                pre_stmts.push(CStmt::VarDecl {
                                    name: tmp.clone(),
                                    ty: ty.clone(),
                                    init: Some(c_index),
                                });
                                tmp
                            }
                        };
                        self.var_types.insert(tmp.clone(), ty);
                        let captured = ast::Expr::At {
                            base: base.clone(),
                            index: Box::new(ast::Expr::Ident {
                                name: tmp,
                                span: span.clone(),
                            }),
                            span: span.clone(),
                        };
                        c_lhs = self.lower_expr(&captured, &mut pre_stmts);
                    }
                }
                pre_stmts.extend(rhs_pre);
                // Nor assign one: copy (#153).
                if matches!(lhs_ty, CType::Array(..)) {
                    pre_stmts.push(array_copy(c_lhs, c_rhs, &lhs_ty));
                    return pre_stmts;
                }
                pre_stmts.push(CStmt::Assign {
                    lhs: c_lhs,
                    rhs: c_rhs,
                });
                pre_stmts
            }
            ast::Stmt::Return {
                value: Some(value),
                tail: true,
                ..
            } => self.lower_become(value),
            ast::Stmt::Return { value, .. } => {
                let mut pre_stmts = Vec::new();
                let ret_ty = self.current_return_type.clone().unwrap_or(CType::Void);
                // A predicate's expression proven never to trap (RFC 0023)
                // needs none of its checks.
                let unchecked = self.current_pred
                    && value.as_ref().is_some_and(|v| {
                        self.proven_at(crate::discharge::ObligationKind::Assert, &v.span())
                            || crate::fault::active("pred-checks-dropped-unproven")
                    });
                let was_unsafe = self.in_unsafe;
                self.in_unsafe = was_unsafe || unchecked;
                let mut c_value = value
                    .as_ref()
                    .map(|v| self.lower_expr_expecting(v, &ret_ty, &mut pre_stmts));
                self.in_unsafe = was_unsafe;
                if let (Some(v), Some(cv)) = (value, c_value.take()) {
                    c_value = Some(match self.flow_alias(v) {
                        Some(alias) => {
                            self.refine_flow(&alias, v, cv, ret_ty.clone(), &mut pre_stmts)
                        }
                        None => cv,
                    });
                }

                // Pending `defer` bodies run after the return value is
                // evaluated and before control leaves the function, so
                // capture the value first: a defer may modify it.
                let defers = self.pending_defers(|_| false);
                if !defers.is_empty() {
                    if let Some(cv) = c_value.take() {
                        let tmp = self.fresh_temp();
                        let ret_ty = self.current_return_type.clone().unwrap_or(CType::Int32);
                        pre_stmts.push(CStmt::VarDecl {
                            name: tmp.clone(),
                            ty: ret_ty,
                            init: Some(cv),
                        });
                        c_value = Some(CExpr::Ident(tmp));
                    }
                    let c_defers = self.lower_defers(&defers);
                    pre_stmts.extend(c_defers);
                }

                if self.current_ensures.is_empty() {
                    pre_stmts.push(CStmt::Return(c_value));
                    return pre_stmts;
                }

                // Capture the return value into a temp so each
                // `@ensures(...)` clause can reference it via the
                // magic `result` identifier. The clauses are
                // lowered after the capture so a `result` ident in
                // the clause resolves to the temp; the variable's
                // C name has to match exactly what `rewrite_result`
                // substitutes — `__ensures_result`.
                let ensures = self.current_ensures.clone();
                if let Some(cv) = c_value {
                    let ret_ty = self.current_return_type.clone().unwrap_or(CType::Int32);
                    pre_stmts.push(CStmt::VarDecl {
                        name: ENSURES_RESULT.to_string(),
                        ty: ret_ty.clone(),
                        init: Some(cv),
                    });
                    self.var_types.insert(ENSURES_RESULT.to_string(), ret_ty);
                    for (idx, cond) in ensures.iter().enumerate() {
                        // Stage 2.1: elide the runtime trap for any
                        // ensures clause the discharge pass proved.
                        if self.elide_check(
                            &self.current_fn_name,
                            crate::discharge::ObligationKind::Ensures,
                            idx,
                        ) {
                            continue;
                        }
                        let rewritten = rewrite_result_ident(cond);
                        let mut pre: Vec<CStmt> = Vec::new();
                        let c_cond = self.lower_clause(&rewritten, &mut pre);
                        pre_stmts.extend(pre);
                        let negated = CExpr::Unary {
                            op: CUnaryOp::Not,
                            operand: Box::new(c_cond),
                        };
                        pre_stmts.push(CStmt::If {
                            cond: negated,
                            then: vec![self.contract_fail_stmt(
                                crate::discharge::ObligationKind::Ensures,
                                &self.current_fn_name,
                                cond,
                            )],
                            else_: None,
                        });
                    }
                    pre_stmts.push(CStmt::Return(Some(CExpr::Ident(
                        ENSURES_RESULT.to_string(),
                    ))));
                } else {
                    // void return: no `result` to capture; just
                    // emit the checks then `return;`.
                    for (idx, cond) in ensures.iter().enumerate() {
                        if self.elide_check(
                            &self.current_fn_name,
                            crate::discharge::ObligationKind::Ensures,
                            idx,
                        ) {
                            continue;
                        }
                        let mut pre: Vec<CStmt> = Vec::new();
                        let c_cond = self.lower_clause(cond, &mut pre);
                        pre_stmts.extend(pre);
                        let negated = CExpr::Unary {
                            op: CUnaryOp::Not,
                            operand: Box::new(c_cond),
                        };
                        pre_stmts.push(CStmt::If {
                            cond: negated,
                            then: vec![self.contract_fail_stmt(
                                crate::discharge::ObligationKind::Ensures,
                                &self.current_fn_name,
                                cond,
                            )],
                            else_: None,
                        });
                    }
                    pre_stmts.push(CStmt::Return(None));
                }
                pre_stmts
            }
            ast::Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let mut pre_stmts = Vec::new();
                let c_cond = self.lower_expr(cond, &mut pre_stmts);
                let c_then = self.lower_block(then_block);
                let c_else = else_block.as_ref().map(|eb| match eb {
                    ast::ElseBranch::Else(block) => self.lower_block(block),
                    ast::ElseBranch::ElseIf(if_stmt) => self.lower_stmt(if_stmt),
                });
                pre_stmts.push(CStmt::If {
                    cond: c_cond,
                    then: c_then,
                    else_: c_else,
                });
                pre_stmts
            }
            ast::Stmt::While {
                cond,
                body,
                invariants,
                ..
            } => {
                // `@invariant` checks run at the head of every iteration,
                // before the condition (#23).
                let mut cond_pre = self.invariant_checks(invariants);
                let c_cond = self.lower_expr(cond, &mut cond_pre);
                let (c_body, _) = self.lower_loop_body(body, None);
                if cond_pre.is_empty() {
                    return vec![CStmt::While {
                        cond: c_cond,
                        body: c_body,
                    }];
                }
                // The condition needs statements (checks, short-circuit
                // temporaries). They must run on every iteration, so
                // they go inside the loop: `while (true) { <pre>; if
                // (!cond) break; <body> }`. `continue` re-enters at
                // the top and re-evaluates the condition.
                let mut loop_body = cond_pre;
                loop_body.push(loop_exit_unless(c_cond));
                loop_body.extend(c_body);
                vec![CStmt::While {
                    cond: CExpr::BoolLit(true),
                    body: loop_body,
                }]
            }
            // A `@decreases` measure (#294) is proof-only: no C.
            ast::Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                span,
                ..
            } => self.lower_for(
                init.as_ref(),
                cond.as_ref(),
                step.as_ref(),
                body,
                invariants,
                span,
            ),
            ast::Stmt::Assert { cond, span } => {
                use crate::discharge::ObligationKind as K;
                if !self.current_checks_contracts || !self.spec_check_kept(K::Assert, span) {
                    return Vec::new();
                }
                let id = self
                    .obligation_id_at(K::Assert, span)
                    .map(|id| format!("{}: ", id))
                    .unwrap_or_default();
                let message = format!(
                    "{}@assert({}) in {}",
                    id,
                    crate::fmt::expr_to_source(cond),
                    self.fn_display(&self.current_fn_name)
                );
                let mut out = Vec::new();
                let c_cond = self.lower_spec_expr(cond, &mut out);
                out.push(CStmt::If {
                    cond: CExpr::Unary {
                        op: CUnaryOp::Not,
                        operand: Box::new(CExpr::Paren(Box::new(c_cond))),
                    },
                    then: vec![Self::fail_stmt(message)],
                    else_: None,
                });
                out
            }
            ast::Stmt::Defer { body, .. } => {
                // Registered on the enclosing block scope; emitted at
                // every exit from it.
                if let Some(scope) = self.scopes.last_mut() {
                    scope.defers.push(body.clone());
                }
                vec![]
            }
            ast::Stmt::Expr { expr, .. } => {
                let mut pre_stmts = Vec::new();
                let c_expr = self.lower_expr(expr, &mut pre_stmts);
                pre_stmts.push(CStmt::Expr(c_expr));
                pre_stmts
            }
            ast::Stmt::Block(block) => {
                vec![CStmt::Block(self.lower_block(block))]
            }
            ast::Stmt::Unsafe { body, .. } => {
                // In C, unsafe just means the type checker allowed it
                // Track unsafe context to disable runtime checks
                let was_unsafe = self.in_unsafe;
                self.in_unsafe = true;
                self.saw_unsafe = true;
                let stmts = self.lower_block(body);
                self.in_unsafe = was_unsafe;
                stmts
            }
            ast::Stmt::Discard { expr, .. } => {
                // Discard the result of an expression (cast to void in C)
                let mut pre_stmts = Vec::new();
                let c_expr = self.lower_expr(expr, &mut pre_stmts);
                pre_stmts.push(CStmt::Expr(CExpr::Cast {
                    ty: CType::Void,
                    expr: Box::new(c_expr),
                }));
                pre_stmts
            }
            ast::Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                // if let some(name) = expr { ... } else { ... }
                // Lowers to:
                //   fc_opt_T __tmp = expr;
                //   if (__tmp.has_value) {
                //       T name = __tmp.value;
                //       ... then_block ...
                //   } else {
                //       ... else_block ...
                //   }
                // and for a `res`, `.is_ok` / `.ok` / `.err` (#137), with
                // `else err(e)` binding `e = __tmp.err` in the else branch.
                let mut pre_stmts = Vec::new();
                let scrutinee_ty = self.infer_expr_type(expr);
                let c_expr = self.lower_expr_expecting(expr, &scrutinee_ty, &mut pre_stmts);

                let is_opt = !matches!(scrutinee_ty, CType::Res(..));
                let tag = pattern.tag(is_opt);
                let (then_field, else_field, then_ty, else_ty) = match &scrutinee_ty {
                    CType::Opt(inner) => ("value", "value", (**inner).clone(), CType::Void),
                    CType::Res(ok, err) if tag == ast::Tag::Err => {
                        ("err", "ok", (**err).clone(), (**ok).clone())
                    }
                    CType::Res(ok, err) => ("ok", "err", (**ok).clone(), (**err).clone()),
                    _ => ("value", "value", CType::Int32, CType::Void), // Fallback if type inference fails
                };

                // Create temporary for the scrutinee
                let tmp = self.fresh_temp();
                pre_stmts.push(CStmt::VarDecl {
                    name: tmp.clone(),
                    ty: scrutinee_ty.clone(),
                    init: Some(c_expr),
                });

                // Bind `name` (and the else branch's name) to the payload.
                // Register each binding's type so expressions over it
                // (`some(v * 2)`, overflow checks) are typed.
                let bind = |this: &mut Self, n: &str, ty: CType, field: &str| {
                    this.var_types.insert(n.to_string(), ty.clone());
                    CStmt::VarDecl {
                        name: c_local_name(n),
                        ty,
                        init: Some(CExpr::Field {
                            base: Box::new(CExpr::Ident(tmp.clone())),
                            field: field.to_string(),
                        }),
                    }
                };
                let mut then_stmts = vec![bind(self, name, then_ty, then_field)];
                then_stmts.extend(self.lower_block(then_block));

                // Build the else block if present
                let else_stmts = else_block.as_ref().map(|eb| {
                    let mut out = Vec::new();
                    if let Some(n) = else_name {
                        out.push(bind(self, n, else_ty.clone(), else_field));
                    }
                    out.extend(self.lower_block(eb));
                    out
                });

                let flag = CExpr::Field {
                    base: Box::new(CExpr::Ident(tmp)),
                    field: if is_opt { "has_value" } else { "is_ok" }.to_string(),
                };
                pre_stmts.push(CStmt::If {
                    cond: if tag == ast::Tag::Err {
                        CExpr::Unary {
                            op: CUnaryOp::Not,
                            operand: Box::new(flag),
                        }
                    } else {
                        flag
                    },
                    then: then_stmts,
                    else_: else_stmts,
                });

                pre_stmts
            }
            ast::Stmt::Match {
                scrutinee, arms, ..
            } => self.lower_match(scrutinee, arms),
            ast::Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                let mut pre_stmts = Vec::new();
                let scrutinee_ty = self.infer_expr_type(expr);
                let c_expr = self.lower_expr(expr, &mut pre_stmts);

                self.scopes.push(Scope::new(ScopeKind::Switch));
                let c_cases: Vec<(CExpr, Vec<CStmt>)> = cases
                    .iter()
                    .map(|case| {
                        let value = self.lower_const_expr(&case.value, &scrutinee_ty);
                        let mut case_stmts = case_body(self.lower_stmts_scoped(&case.stmts, false));
                        case_stmts.push(CStmt::Break);
                        (value, case_stmts)
                    })
                    .collect();

                let c_default = default.as_ref().map(|stmts| {
                    let mut d = case_body(self.lower_stmts_scoped(stmts, false));
                    d.push(CStmt::Break);
                    d
                });
                self.scopes.pop();

                pre_stmts.push(CStmt::Switch {
                    expr: c_expr,
                    cases: c_cases,
                    default: c_default,
                });

                pre_stmts
            }
            ast::Stmt::Break { .. } => {
                let defers = self
                    .pending_defers(|k| matches!(k, ScopeKind::Loop { .. } | ScopeKind::Switch));
                let mut out = self.lower_defers(&defers);
                out.push(CStmt::Break);
                out
            }
            ast::Stmt::Continue { .. } => {
                let defers = self.pending_defers(|k| matches!(k, ScopeKind::Loop { .. }));
                let mut out = self.lower_defers(&defers);
                // In a `for` loop with a step, `continue` must still run
                // the step, so it jumps to the label in front of it.
                let mut jump = CStmt::Continue;
                for scope in self.scopes.iter_mut().rev() {
                    if let ScopeKind::Loop {
                        continue_label,
                        label_used,
                    } = &mut scope.kind
                    {
                        if let Some(label) = continue_label {
                            *label_used = true;
                            jump = CStmt::Goto(label.clone());
                        }
                        break;
                    }
                }
                out.push(jump);
                out
            }
        }
    }

    /// Lower `for (init; cond; step) body`.
    ///
    /// ```c
    /// {
    ///     <init>;
    ///     while (cond) {            // `while (true)` if cond needs statements:
    ///         <body>                //     <cond pre>; if (!cond) break;
    ///         <step>;
    ///     }
    /// }
    /// ```
    ///
    /// The step is a statement (`i = i + 1` lowers to an overflow check
    /// plus an assignment), so it cannot live in a C `for` header. When
    /// the body `continue`s, it jumps to a label in front of the step.
    fn lower_for(
        &mut self,
        init: Option<&ast::ForInit>,
        cond: Option<&ast::Expr>,
        step: Option<&ast::ForStep>,
        body: &ast::Block,
        invariants: &[ast::Expr],
        span: &crate::lexer::Span,
    ) -> Vec<CStmt> {
        // Synthetic statements carry an empty span so they get no
        // `#line` mark of their own.
        let no_span = span.start..span.start;
        let mut outer = Vec::new();
        if let Some(init) = init {
            let stmt = match init {
                ast::ForInit::Let { name, ty, init } => ast::Stmt::Let {
                    name: name.clone(),
                    ty: ty.clone(),
                    init: init.clone(),
                    span: no_span.clone(),
                },
                ast::ForInit::Assign { lhs, rhs } => ast::Stmt::Assign {
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                    span: no_span.clone(),
                },
                ast::ForInit::Call(e) => ast::Stmt::Expr {
                    expr: e.clone(),
                    span: no_span.clone(),
                },
            };
            outer.extend(self.lower_stmt(&stmt));
        }

        // `@invariant` checks run at the head of every iteration, after
        // the step and before the condition (#23).
        let mut cond_pre = self.invariant_checks(invariants);
        let c_cond = cond.map(|c| self.lower_expr(c, &mut cond_pre));

        let label = step.map(|_| {
            let l = format!("__fc_continue{}", self.label_counter);
            self.label_counter += 1;
            l
        });
        let (c_body, label_used) = self.lower_loop_body(body, label.clone());

        let step_stmts = step
            .map(|step| {
                let stmt = match step {
                    ast::ForStep::Assign { lhs, rhs } => ast::Stmt::Assign {
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                        span: no_span.clone(),
                    },
                    ast::ForStep::Call(e) => ast::Stmt::Expr {
                        expr: e.clone(),
                        span: no_span.clone(),
                    },
                };
                self.lower_stmt(&stmt)
            })
            .unwrap_or_default();

        let mut loop_body = Vec::new();
        let while_cond = if cond_pre.is_empty() {
            c_cond.unwrap_or(CExpr::BoolLit(true))
        } else {
            loop_body.extend(cond_pre);
            if let Some(c) = c_cond {
                loop_body.push(loop_exit_unless(c));
            }
            CExpr::BoolLit(true)
        };
        match label {
            Some(label) if label_used => {
                // Keep the body's declarations in their own block so
                // the forward `goto` never crosses into a scope, and
                // put the step in a block too: a C11 label must be
                // followed by a statement, not a declaration.
                loop_body.push(CStmt::Block(c_body));
                loop_body.push(CStmt::Label(label));
                loop_body.push(CStmt::Block(step_stmts));
            }
            _ => {
                loop_body.extend(c_body);
                loop_body.extend(step_stmts);
            }
        }
        outer.push(CStmt::While {
            cond: while_cond,
            body: loop_body,
        });
        vec![CStmt::Block(outer)]
    }

    /// Lower `expr` in a context that fixes its type (`let` annotation,
    /// return type, parameter type). `Void` means "unknown".
    fn lower_expr_expecting(
        &mut self,
        expr: &ast::Expr,
        expected: &CType,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        if !matches!(expected, CType::Void) {
            self.expected_ty = Some(expected.clone());
        }
        let out = self.lower_expr(expr, pre_stmts);
        self.expected_ty = None;
        out
    }

    fn lower_expr(&mut self, expr: &ast::Expr, pre_stmts: &mut Vec<CStmt>) -> CExpr {
        // The expected type applies to this expression only, never to
        // its operands; constructors that need it re-seed it for their
        // payload below.
        let expected = self.expected_ty.take();
        match expr {
            ast::Expr::IntLit { value, .. } => CExpr::IntLit(value.to_string()),
            // C has no digit separators: `1_000.5` is `1000.5`.
            ast::Expr::FloatLit { raw, .. } => CExpr::FloatLit(raw.replace('_', "")),
            ast::Expr::BoolLit { value, .. } => CExpr::BoolLit(*value),
            ast::Expr::Ident { name, .. } => {
                let c_name = self.resolve_ident(name);
                // A unit variant of an enum with payloads is built by its
                // constructor (RFC 0011).
                if !self.var_types.contains_key(name) && self.unit_ctors.contains(&c_name) {
                    CExpr::Call {
                        func: Box::new(CExpr::Ident(c_name)),
                        args: Vec::new(),
                    }
                } else {
                    CExpr::Ident(c_name)
                }
            }
            ast::Expr::IsVariant { value, variant, .. } => {
                self.lower_is_variant(value, variant, pre_stmts)
            }
            ast::Expr::Binary { op, lhs, rhs, span } => {
                // Handle short-circuit operators with temporaries
                match op {
                    ast::BinOp::And => {
                        // a && b becomes: bool __tmp; if (a) { __tmp = b; } else { __tmp = false; }
                        // The right operand's pre-statements (checks,
                        // temporaries) belong to the branch that
                        // evaluates it, never before the whole `&&`.
                        let tmp = self.fresh_temp();
                        let c_lhs = self.lower_expr(lhs, pre_stmts);
                        let mut then = Vec::new();
                        let c_rhs = self.lower_expr(rhs, &mut then);
                        then.push(CStmt::Assign {
                            lhs: CExpr::Ident(tmp.clone()),
                            rhs: c_rhs,
                        });

                        pre_stmts.push(CStmt::VarDecl {
                            name: tmp.clone(),
                            ty: CType::Bool,
                            init: None,
                        });
                        pre_stmts.push(CStmt::If {
                            cond: c_lhs,
                            then,
                            else_: Some(vec![CStmt::Assign {
                                lhs: CExpr::Ident(tmp.clone()),
                                rhs: CExpr::BoolLit(false),
                            }]),
                        });
                        CExpr::Ident(tmp)
                    }
                    ast::BinOp::Or => {
                        // a || b becomes: bool __tmp; if (a) { __tmp = true; } else { __tmp = b; }
                        // As for `&&`: the right operand's pre-statements
                        // run only on the branch that evaluates it.
                        let tmp = self.fresh_temp();
                        let c_lhs = self.lower_expr(lhs, pre_stmts);
                        let mut else_ = Vec::new();
                        let c_rhs = self.lower_expr(rhs, &mut else_);
                        else_.push(CStmt::Assign {
                            lhs: CExpr::Ident(tmp.clone()),
                            rhs: c_rhs,
                        });

                        pre_stmts.push(CStmt::VarDecl {
                            name: tmp.clone(),
                            ty: CType::Bool,
                            init: None,
                        });
                        pre_stmts.push(CStmt::If {
                            cond: c_lhs,
                            then: vec![CStmt::Assign {
                                lhs: CExpr::Ident(tmp.clone()),
                                rhs: CExpr::BoolLit(true),
                            }],
                            else_: Some(else_),
                        });
                        CExpr::Ident(tmp)
                    }
                    // `f32ieee` / `f64ieee` (RFC 0020): IEEE 754 division,
                    // an infinity or a NaN for a zero divisor, no check.
                    ast::BinOp::Div
                        if matches!(
                            self.infer_expr_type(lhs),
                            CType::FloatIeee | CType::DoubleIeee
                        ) =>
                    {
                        let (c_lhs, c_rhs) = self.lower_operand_pair(lhs, rhs, pre_stmts);
                        CExpr::Binary {
                            op: self.lower_binop(*op),
                            lhs: Box::new(c_lhs),
                            rhs: Box::new(c_rhs),
                        }
                    }
                    ast::BinOp::Div | ast::BinOp::Rem => {
                        // Safe code traps on a zero divisor and, for a
                        // signed type, on `MIN / -1` and `MIN % -1`, whose
                        // quotient doesn't fit (#149; undefined in C at
                        // `int` width and above). A float divisor traps on
                        // `0.0` and `-0.0` (`rhs == 0` compares them equal).
                        let div_ty = self.infer_expr_type(lhs);
                        let (mut c_lhs, mut c_rhs) = self.lower_operand_pair(lhs, rhs, pre_stmts);
                        // The divisor is a variable of a refined type whose
                        // predicate rules out zero, and every flow into it
                        // is checked or proven (#22).
                        let nonzero = self.refinements.as_ref().is_some_and(|r| {
                            r.nonzero_divisions
                                .contains(&(self.current_fn_name.clone(), span.clone()))
                        });

                        // Or discharge proved the division can't trap (#63).
                        let proven = self.safety_check_removed(
                            crate::discharge::ObligationKind::DivByZero,
                            span,
                            vir_type_name(&div_ty),
                        );
                        // Or the divisor is a constant: an integer literal,
                        // possibly negated or `cast` to a type that holds it
                        // (`n / cast(u64, 10)`), checked here rather than at
                        // run time.
                        let constant = literal_divisor(rhs);
                        let min = int_min(&div_ty);
                        let zero_check = !nonzero && !proven && constant.is_none_or(|v| v == 0);
                        let min_check =
                            !proven && min.is_some() && constant.is_none_or(|v| v == -1);

                        // The operands appear in the checks and in the
                        // division: evaluate a call only once.
                        if min_check && self.has_side_effects(lhs) {
                            c_lhs = self.capture_value(lhs, c_lhs, Some(div_ty.clone()), pre_stmts);
                        }
                        if (zero_check || min_check) && self.has_side_effects(rhs) {
                            let fallback = self.infer_expr_type(lhs);
                            c_rhs = self.capture_value(rhs, c_rhs, Some(fallback), pre_stmts);
                        }
                        if zero_check {
                            pre_stmts.push(checks::div_zero_check(c_rhs.clone()));
                        }
                        if min_check && let Some(min) = min {
                            pre_stmts.push(checks::div_overflow_check(
                                c_lhs.clone(),
                                c_rhs.clone(),
                                min,
                            ));
                        }

                        let quotient = CExpr::Binary {
                            op: self.lower_binop(*op),
                            lhs: Box::new(c_lhs),
                            rhs: Box::new(c_rhs),
                        };
                        // `i8` / `i16` division is computed in `int`: back
                        // to the operand type, like every narrow result.
                        narrow_cast(quotient, &div_ty)
                    }
                    ast::BinOp::Add | ast::BinOp::Sub | ast::BinOp::Mul => {
                        // Integer arithmetic traps on overflow, in safe
                        // code and in `unsafe` blocks (#336): signed, and
                        // since 1.6 unsigned (RFC 0033) outside an
                        // `@overflow(wrap)` function.
                        let expr_ty = self.infer_expr_type(lhs);
                        let (c_lhs, c_rhs) = self.lower_operand_pair(lhs, rhs, pre_stmts);

                        // Check if this is a signed integer type, unless
                        // discharge proved the operation can't overflow
                        // (#63): then it is plain C arithmetic.
                        let proven = self.safety_check_removed(
                            crate::discharge::ObligationKind::Overflow,
                            span,
                            vir_type_name(&expr_ty),
                        );
                        if proven {
                            let plain = CExpr::Binary {
                                op: self.lower_binop(*op),
                                lhs: Box::new(c_lhs),
                                rhs: Box::new(c_rhs),
                            };
                            narrow_cast(plain, &expr_ty)
                        } else if Self::is_signed_integer(&expr_ty)
                            || (Self::is_unsigned_integer(&expr_ty)
                                && !self.current_wraps
                                && !self.counted_steps.contains(span)
                                && !crate::fault::active("lower-unsigned-unchecked"))
                        {
                            let tmp = self.fresh_temp();
                            let (decl, check) = match op {
                                ast::BinOp::Add => {
                                    checks::overflow_check_add(c_lhs, c_rhs, &tmp, expr_ty)
                                }
                                ast::BinOp::Sub => {
                                    checks::overflow_check_sub(c_lhs, c_rhs, &tmp, expr_ty)
                                }
                                ast::BinOp::Mul => {
                                    checks::overflow_check_mul(c_lhs, c_rhs, &tmp, expr_ty)
                                }
                                _ => unreachable!(),
                            };
                            pre_stmts.push(decl);
                            pre_stmts.push(check);
                            CExpr::Ident(tmp)
                        } else {
                            // Unsigned in an `@overflow(wrap)` function (RFC
                            // 0033): wraps, `u8` / `u16` at their width
                            // (#148, #149). The step of a counted loop: it
                            // can't overflow. Floats: IEEE 754.
                            narrow_arith(self.lower_binop(*op), c_lhs, c_rhs, &expr_ty)
                        }
                    }
                    ast::BinOp::Shl | ast::BinOp::Shr => {
                        self.lower_shift(*op, lhs, rhs, span, pre_stmts)
                    }
                    _ => {
                        let (c_lhs, c_rhs) = self.lower_operand_pair(lhs, rhs, pre_stmts);
                        CExpr::Binary {
                            op: self.lower_binop(*op),
                            lhs: Box::new(c_lhs),
                            rhs: Box::new(c_rhs),
                        }
                    }
                }
            }
            ast::Expr::Unary { op, operand, span } => {
                let operand_ty = self.infer_expr_type(operand);
                let c_operand = self.lower_expr(operand, pre_stmts);
                // Signed negation overflows for MIN (`-INT32_MIN` is UB in
                // C), so it traps like signed + - *; unsigned negation
                // (`0 - x`) traps unless `x` is 0, since 1.6 (RFC 0033),
                // outside an `@overflow(wrap)` function. Negated literals
                // are constants and need no check, nor does a negation
                // discharge proved can't overflow (#63).
                if matches!(op, ast::UnaryOp::Neg)
                    && (Self::is_signed_integer(&operand_ty)
                        || (Self::is_unsigned_integer(&operand_ty)
                            && !self.current_wraps
                            && !crate::fault::active("lower-unsigned-unchecked")))
                    && !matches!(**operand, ast::Expr::IntLit { .. })
                    && !self.safety_check_removed(
                        crate::discharge::ObligationKind::Overflow,
                        span,
                        vir_type_name(&operand_ty),
                    )
                {
                    let tmp = self.fresh_temp();
                    let (decl, check) = checks::overflow_check_sub(
                        CExpr::IntLit("0".to_string()),
                        c_operand,
                        &tmp,
                        operand_ty,
                    );
                    pre_stmts.push(decl);
                    pre_stmts.push(check);
                    return CExpr::Ident(tmp);
                }
                let e = CExpr::Unary {
                    op: self.lower_unaryop(*op),
                    operand: Box::new(c_operand),
                };
                // `-x` and `~x` on a `u8` / `u16` wrap at its width; C
                // computes them in `int` (#149).
                match op {
                    ast::UnaryOp::Neg | ast::UnaryOp::BitNot => narrow_cast(e, &operand_ty),
                    ast::UnaryOp::Not => e,
                }
            }
            ast::Expr::Paren { inner, .. } => {
                self.expected_ty = expected;
                let c_inner = self.lower_expr(inner, pre_stmts);
                CExpr::Paren(Box::new(c_inner))
            }
            ast::Expr::Call { callee, args, span } => {
                self.note_call(callee, span);
                let c_callee = self.lower_expr(callee, pre_stmts);
                let param_types: Vec<CType> = match &c_callee {
                    CExpr::Ident(name) => {
                        self.fn_param_types.get(name).cloned().unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                // A direct call to a function with refined parameters: each
                // such argument is checked here, at the call (#22). No local
                // can share such a function's name (`crate::refine`).
                let refined: Vec<Option<String>> = match (callee.as_ref(), &c_callee) {
                    (ast::Expr::Ident { name, .. }, CExpr::Ident(c_name))
                        if !self.var_types.contains_key(name) =>
                    {
                        self.refined_params.get(c_name).cloned().unwrap_or_default()
                    }
                    _ => Vec::new(),
                };

                // Create temporaries for arguments with side effects to guarantee
                // left-to-right evaluation order (C doesn't guarantee this).
                // Each argument's pre-statements are collected separately:
                // when a later argument hoisted a call, earlier arguments
                // are captured before it so the call cannot run first.
                let mut lowered: Vec<(CExpr, Vec<CStmt>)> = Vec::with_capacity(args.len());
                for (i, arg) in args.iter().enumerate() {
                    let param_ty = param_types.get(i).cloned().unwrap_or(CType::Void);
                    let mut arg_pre = Vec::new();
                    let c_arg = self.lower_expr_expecting(arg, &param_ty, &mut arg_pre);
                    // Only create temporary if arg has side effects
                    let c_arg = if self.has_side_effects(arg) {
                        let tmp = self.fresh_temp();
                        let ty = match param_ty.clone() {
                            CType::Void => self.infer_expr_type(arg),
                            ty => ty,
                        };
                        arg_pre.push(CStmt::VarDecl {
                            name: tmp.clone(),
                            ty,
                            init: Some(c_arg),
                        });
                        CExpr::Ident(tmp)
                    } else {
                        c_arg
                    };
                    let c_arg = match refined.get(i) {
                        Some(Some(alias)) => {
                            let ty = match param_ty {
                                CType::Void => self.infer_expr_type(arg),
                                ty => ty,
                            };
                            self.refine_flow(alias, arg, c_arg, ty, &mut arg_pre)
                        }
                        _ => c_arg,
                    };
                    lowered.push((c_arg, arg_pre));
                }
                let operands = args
                    .iter()
                    .zip(lowered)
                    .map(|(arg, (c_arg, arg_pre))| (arg, c_arg, arg_pre))
                    .collect();
                let mut c_args = self.sequence_operands(operands, pre_stmts);
                // A constant table passed by value: the callee copies it on
                // entry and never writes through its argument, so the
                // `const` of the C array is cast away (RFC 0022).
                for (i, (arg, c_arg)) in args.iter().zip(c_args.iter_mut()).enumerate() {
                    if let (Some(CType::Array(elem, _)), ast::Expr::Ident { name, .. }) =
                        (param_types.get(i), arg)
                        && !self.var_types.contains_key(name)
                        && self.lookup_const(name, &self.module_path).is_some()
                    {
                        let inner = std::mem::replace(c_arg, CExpr::IntLit(String::new()));
                        *c_arg = CExpr::Cast {
                            ty: CType::Ptr(elem.clone()),
                            expr: Box::new(inner),
                        };
                    }
                }

                // Arguments passed through a C `...` (#181): cast each to
                // the type C's default argument promotions give it, spelled
                // out, so the C says what the callee's `va_arg` must read
                // (`%d` int, `%lld` long long, `%f` double, `%s`, `%p`).
                if let CExpr::Ident(name) = &c_callee
                    && self.variadic_fns.contains(name)
                {
                    let fixed = param_types.len();
                    for (arg, c_arg) in args.iter().zip(c_args.iter_mut()).skip(fixed) {
                        if let Some(ty) = variadic_c_type(&self.infer_expr_type(arg)) {
                            let inner = std::mem::replace(c_arg, CExpr::IntLit(String::new()));
                            *c_arg = CExpr::Cast {
                                ty,
                                expr: Box::new(inner),
                            };
                        }
                    }
                }

                // C library functions take and return `char*` where fastC
                // says `raw(u8)` / `rawm(u8)`. Bridge the signedness at the
                // call boundary (C's `-Wpointer-sign`, an error under
                // `-Werror`). Only for externs the system headers declare;
                // externs fastC prototypes itself already match exactly.
                let library_extern = match &c_callee {
                    CExpr::Ident(name) => {
                        self.extern_names.contains(name) && c_names::is_c_library_name(name)
                    }
                    _ => false,
                };
                if library_extern {
                    let c_args = c_args
                        .into_iter()
                        .enumerate()
                        .map(|(i, arg)| match param_types.get(i).and_then(char_ptr_for) {
                            Some(ty) => CExpr::Cast {
                                ty,
                                expr: Box::new(arg),
                            },
                            None => arg,
                        })
                        .collect();
                    let call = CExpr::Call {
                        func: Box::new(c_callee.clone()),
                        args: c_args,
                    };
                    let ret_ty = match &c_callee {
                        CExpr::Ident(name) => self.fn_return_types.get(name).cloned(),
                        _ => None,
                    };
                    return match ret_ty {
                        Some(ty) if char_ptr_for(&ty).is_some() => CExpr::Cast {
                            ty,
                            expr: Box::new(call),
                        },
                        _ => call,
                    };
                }

                CExpr::Call {
                    func: Box::new(c_callee),
                    args: c_args,
                }
            }
            // A `Str`'s length (RFC 0017): its bytes' vector's, `s.data.len`.
            ast::Expr::Field { base, field, span }
                if field == "len" && self.container_kind(base) == Some(true) =>
            {
                let data = ast::Expr::Field {
                    base: base.clone(),
                    field: "data".to_string(),
                    span: span.clone(),
                };
                let c_data = self.lower_expr(&data, pre_stmts);
                CExpr::Field {
                    base: Box::new(c_data),
                    field: "len".to_string(),
                }
            }
            ast::Expr::Field { base, field, .. } => {
                let mut c_base = self.lower_expr(base, pre_stmts);
                // Field access auto-derefs through `ref`/`mref` (#126):
                // typecheck accepts `v.len` on `v: ref(Vec[u8])`, so the
                // C must read `(*v).len`, not `v.len`.
                if matches!(
                    self.infer_expr_type(base),
                    CType::Ptr(_) | CType::ConstPtr(_)
                ) {
                    c_base = CExpr::Deref(Box::new(c_base));
                }
                CExpr::Field {
                    base: Box::new(c_base),
                    field: c_field_name(field),
                }
            }
            ast::Expr::Addr { operand, .. } => {
                let operand_ty = self.infer_expr_type(operand);
                let c_operand = self.lower_expr(operand, pre_stmts);
                let addr = CExpr::AddrOf(Box::new(c_operand));
                // `&a` on a non-const `int32_t a[4]` is an `int32_t (*)[4]`,
                // which C11 does not convert implicitly to the `const
                // int32_t (*)[4]` a `ref(arr(..))` lowers to (-Wpedantic
                // warns, as does MSVC with C4090). Spell it out (#158).
                if matches!(operand_ty, CType::Array(..)) {
                    CExpr::Cast {
                        ty: CType::ConstPtr(Box::new(operand_ty)),
                        expr: Box::new(addr),
                    }
                } else {
                    addr
                }
            }
            ast::Expr::AddrM { operand, .. } => {
                let c_operand = self.lower_expr(operand, pre_stmts);
                CExpr::AddrOf(Box::new(c_operand))
            }
            ast::Expr::Deref { operand, .. } => {
                let c_operand = self.lower_expr(operand, pre_stmts);
                CExpr::Deref(Box::new(c_operand))
            }
            // `at(v, i)` of a `Vec` / `Str` (or a reference to one) in a
            // contract clause (RFC 0017): `v.data[i]`, after a bounds check
            // against `v.len` that is always kept (clauses have no calls,
            // so base and index are evaluated twice without effect).
            ast::Expr::At { base, index, .. }
                if self.spec_depth > 0 && self.container_kind(base).is_some() =>
            {
                let is_str = self.container_kind(base) == Some(true);
                let vec = if is_str {
                    field_of(base, "data")
                } else {
                    (**base).clone()
                };
                let c_len = self.lower_expr(&field_of(&vec, "len"), pre_stmts);
                let c_data = self.lower_expr(&field_of(&vec, "data"), pre_stmts);
                let c_index = self.lower_expr(index, pre_stmts);
                let signed_index = Self::is_signed_integer(&self.infer_expr_type(index));
                if !crate::fault::active("elim-container-at-unchecked") {
                    pre_stmts.push(checks::bounds_check(c_index.clone(), c_len, signed_index));
                }
                CExpr::Index {
                    base: Box::new(c_data),
                    index: Box::new(c_index),
                }
            }
            ast::Expr::At { base, index, span } => {
                let base_ty = self.infer_expr_type(base);
                // Slices and arrays are bounds-checked in safe code, unless
                // discharge proved the index in range (#88).
                let len_detail = match &base_ty {
                    CType::Slice(_) => self.slice_len_detail(base),
                    CType::Array(_, n) => Some(format!("len {}", n)),
                    _ => None,
                };
                let checked = matches!(base_ty, CType::Slice(_) | CType::Array(..))
                    && !self.in_unsafe
                    && !self.safety_check_removed(
                        crate::discharge::ObligationKind::Bounds,
                        span,
                        len_detail,
                    );
                let mut c_base = self.lower_expr(base, pre_stmts);
                // The bounds check repeats base and index: evaluate a
                // call in either only once.
                if checked && self.has_side_effects(base) {
                    c_base = self.capture_value(base, c_base, None, pre_stmts);
                }
                let mut index_pre = Vec::new();
                let mut c_index = self.lower_expr(index, &mut index_pre);
                if checked && self.has_side_effects(index) {
                    c_index =
                        self.capture_value(index, c_index, Some(CType::SizeT), &mut index_pre);
                }
                // A call in the index (hoisted or inline) must not run
                // before the base is read (#58).
                if stmts_call_user_fn(&index_pre) || expr_calls_user_fn(&c_index) {
                    c_base = self.capture_operand(base, c_base, pre_stmts);
                }
                pre_stmts.extend(index_pre);

                // A negative signed index is out of bounds whatever the
                // length: compared as is, `index >= len` could convert the
                // length to the index's signed type and miss it.
                let signed_index = Self::is_signed_integer(&self.infer_expr_type(index));
                // Check if base is a slice type - slices need bounds checks
                if let CType::Array(_, n) = &base_ty
                    && checked
                {
                    // `if (index >= N) { fc_trap(); }`
                    pre_stmts.push(checks::bounds_check(
                        c_index.clone(),
                        CExpr::IntLit(n.to_string()),
                        signed_index,
                    ));
                }
                if let CType::Slice(_) = base_ty {
                    if checked {
                        // Insert bounds check: if (index >= base.len) { fc_trap(); }
                        pre_stmts.push(checks::bounds_check(
                            c_index.clone(),
                            CExpr::Field {
                                base: Box::new(c_base.clone()),
                                field: "len".to_string(),
                            },
                            signed_index,
                        ));
                    }
                    // Slice access: base.data[index]
                    CExpr::Index {
                        base: Box::new(CExpr::Field {
                            base: Box::new(c_base),
                            field: "data".to_string(),
                        }),
                        index: Box::new(c_index),
                    }
                } else {
                    // Array access: base[index]
                    CExpr::Index {
                        base: Box::new(c_base),
                        index: Box::new(c_index),
                    }
                }
            }
            ast::Expr::Cast { ty, expr, span } => {
                let from = self.infer_expr_type(expr);
                let to = self.lower_type(ty);
                let mut c_expr = self.lower_expr(expr, pre_stmts);
                // A float converted to an integer is undefined in C when
                // the truncated value doesn't fit (or is a NaN): safe code
                // traps instead (RFC 0020), unless discharge proved it fits.
                if is_c_float(&from)
                    && is_c_integer(&to)
                    && !self.in_unsafe
                    && !self.safety_check_removed(
                        crate::discharge::ObligationKind::Overflow,
                        span,
                        float_cast_detail(&from, &to),
                    )
                {
                    c_expr = self.capture_value(expr, c_expr, Some(from.clone()), pre_stmts);
                    pre_stmts.push(checks::float_to_int_check(c_expr.clone(), &from, &to));
                }
                CExpr::Cast {
                    ty: to,
                    expr: Box::new(c_expr),
                }
            }
            ast::Expr::SizeOf { ty, .. } => CExpr::SizeOf(self.lower_type(ty)),
            // `cstr("...")` typechecks as `raw(u8)` (a.k.a. `const uint8_t*`),
            // but a bare C string literal has type `char*`. Wrap in an
            // explicit cast so passing the literal to a `const uint8_t*`
            // parameter doesn't trip `-Wpointer-sign` under `-Werror`.
            ast::Expr::CStr { value, .. } => CExpr::Cast {
                ty: CType::ConstPtr(Box::new(CType::UInt8)),
                expr: Box::new(CExpr::StringLit(value.clone())),
            },
            ast::Expr::Bytes { value, .. } => self.bytes_slice(value),

            // some(value) -> (fc_opt_T){ .has_value = true, .value = value }
            ast::Expr::Some { value, .. } => {
                // Prefer the type the context fixes (`-> opt(T)`, `let x:
                // opt(T)`); inferring from the payload alone yields
                // `opt(void)` whenever the payload's type isn't tracked.
                let inner_ty = match expected {
                    Some(CType::Opt(inner)) => *inner,
                    _ => self.infer_expr_type(value),
                };
                let c_value = self.lower_expr_expecting(value, &inner_ty, pre_stmts);
                CExpr::Compound {
                    ty: CType::Opt(Box::new(inner_ty)),
                    fields: vec![
                        ("has_value".to_string(), CExpr::BoolLit(true)),
                        ("value".to_string(), c_value),
                    ],
                }
            }

            // null(raw(T)) -> ((const T*)0): a null pointer constant of
            // the written type (#176).
            ast::Expr::Null { ty, .. } => CExpr::Cast {
                ty: self.lower_type(ty),
                expr: Box::new(CExpr::IntLit("0".to_string())),
            },

            // none(T) -> (fc_opt_T){ .has_value = false }
            ast::Expr::None { ty, .. } => {
                let inner_ty = self.lower_type(ty);
                CExpr::Compound {
                    ty: CType::Opt(Box::new(inner_ty)),
                    fields: vec![("has_value".to_string(), CExpr::BoolLit(false))],
                }
            }

            // ok(value) -> (fc_res_T_E){ .is_ok = true, .ok = value }
            // Note: Without full type info, we can only infer the ok type, err is Void
            ast::Expr::Ok { value, .. } => {
                let (ok_ty, err_ty) = match expected {
                    Some(CType::Res(ok, err)) => (*ok, *err),
                    _ => (self.infer_expr_type(value), CType::Void),
                };
                let c_value = self.lower_expr_expecting(value, &ok_ty, pre_stmts);
                CExpr::Compound {
                    ty: CType::Res(Box::new(ok_ty), Box::new(err_ty)),
                    fields: vec![
                        ("is_ok".to_string(), CExpr::BoolLit(true)),
                        ("ok".to_string(), c_value),
                    ],
                }
            }

            // err(value) -> (fc_res_T_E){ .is_ok = false, .err = value }
            // Note: Without full type info, we can only infer the err type, ok is Void
            ast::Expr::Err { value, .. } => {
                let (ok_ty, err_ty) = match expected {
                    Some(CType::Res(ok, err)) => (*ok, *err),
                    _ => (CType::Void, self.infer_expr_type(value)),
                };
                let c_value = self.lower_expr_expecting(value, &err_ty, pre_stmts);
                CExpr::Compound {
                    ty: CType::Res(Box::new(ok_ty), Box::new(err_ty)),
                    fields: vec![
                        ("is_ok".to_string(), CExpr::BoolLit(false)),
                        ("err".to_string(), c_value),
                    ],
                }
            }

            // `mul_hi(a, b)` and `bit_cast(T, x)` between integers (RFC
            // 0024): runtime helpers, exact on every C compiler.
            ast::Expr::IntFn {
                op: ast::IntFn::MulHi,
                args,
                ..
            } => {
                let ty = self.infer_expr_type(&args[0]);
                let (a, b) = self.lower_operand_pair(&args[0], &args[1], pre_stmts);
                let name = match ty {
                    CType::UInt8 => "fc_mul_hi_u8",
                    CType::UInt16 => "fc_mul_hi_u16",
                    CType::UInt32 => "fc_mul_hi_u32",
                    _ => "fc_mul_hi_u64",
                };
                CExpr::Call {
                    func: Box::new(CExpr::Ident(name.to_string())),
                    args: vec![a, b],
                }
            }
            ast::Expr::IntFn {
                op: ast::IntFn::BitCast(ty),
                args,
                ..
            } => {
                let from = self.infer_expr_type(&args[0]);
                let to = self.lower_type(ty);
                let x = self.lower_expr(&args[0], pre_stmts);
                // A float and its bits (RFC 0020): the runtime's helpers,
                // which read the bits with `memcpy`, exact whatever the C
                // compiler's floating-point options. The width is the
                // written type's.
                if is_c_float(&to) || is_c_float(&from) {
                    let width = if matches!(to, CType::Float | CType::FloatIeee | CType::UInt32) {
                        "32"
                    } else {
                        "64"
                    };
                    let helper = if is_c_float(&to) {
                        format!("fc_f{}_from_bits", width)
                    } else {
                        format!("fc_f{}_bits", width)
                    };
                    CExpr::Call {
                        func: Box::new(CExpr::Ident(helper)),
                        args: vec![x],
                    }
                } else {
                    let helper = match (&from, &to) {
                        (CType::UInt8, CType::Int8) => Some("fc_bits_as_i8"),
                        (CType::UInt16, CType::Int16) => Some("fc_bits_as_i16"),
                        (CType::UInt32, CType::Int32) => Some("fc_bits_as_i32"),
                        (CType::UInt64, CType::Int64) => Some("fc_bits_as_i64"),
                        _ => None,
                    };
                    match helper {
                        Some(name) => CExpr::Call {
                            func: Box::new(CExpr::Ident(name.to_string())),
                            args: vec![x],
                        },
                        // To an unsigned type: a conversion, mod 2^N.
                        None => CExpr::Cast {
                            ty: to,
                            expr: Box::new(CExpr::Paren(Box::new(x))),
                        },
                    }
                }
            }

            // is_some(e) -> (e).has_value, is_err(e) -> !(e).is_ok (#137)
            // The float builtins of RFC 0020, through the runtime's
            // helpers, which read the bits with `memcpy`: exact whatever
            // the C compiler's floating-point options.
            ast::Expr::FloatFn { op, value, .. } => {
                let ty = self.infer_expr_type(value);
                let c_value = self.lower_expr(value, pre_stmts);
                // The width: from the operand (a `float` promoted to `double`
                // keeps its class and sign, so an unknown type is safe as
                // `double`).
                let width = |t: &CType| {
                    if matches!(t, CType::Float | CType::FloatIeee | CType::UInt32) {
                        "32"
                    } else {
                        "64"
                    }
                };
                let helper = match op {
                    ast::FloatFn::IsNan => format!("fc_f{}_is_nan", width(&ty)),
                    ast::FloatFn::IsFinite => format!("fc_f{}_is_finite", width(&ty)),
                    ast::FloatFn::Signbit => format!("fc_f{}_signbit", width(&ty)),
                };
                CExpr::Call {
                    func: Box::new(CExpr::Ident(helper)),
                    args: vec![c_value],
                }
            }
            ast::Expr::Is { tag, value, .. } => {
                let ty = self.infer_expr_type(value);
                let c_value = self.lower_expr_expecting(value, &ty, pre_stmts);
                let flag = CExpr::Field {
                    base: Box::new(CExpr::Paren(Box::new(c_value))),
                    field: if tag.is_opt() { "has_value" } else { "is_ok" }.to_string(),
                };
                if tag.is_positive() {
                    flag
                } else {
                    CExpr::Unary {
                        op: CUnaryOp::Not,
                        operand: Box::new(flag),
                    }
                }
            }

            // unwrap_or(e, d) -> T __tmpB = d; if (__tmpA.has_value) { __tmpB = __tmpA.value; }
            // with `e` captured in `__tmpA` first: both operands are
            // evaluated, left to right (#137).
            ast::Expr::UnwrapOr { value, default, .. } => {
                let ty = self.infer_expr_type(value);
                let (flag, field, payload) = match &ty {
                    CType::Res(ok, _) => ("is_ok", "ok", (**ok).clone()),
                    CType::Opt(inner) => ("has_value", "value", (**inner).clone()),
                    _ => (
                        "has_value",
                        "value",
                        expected.clone().unwrap_or(CType::Int32),
                    ),
                };
                let c_value = self.lower_expr_expecting(value, &ty, pre_stmts);
                let held = self.fresh_temp();
                pre_stmts.push(CStmt::VarDecl {
                    name: held.clone(),
                    ty: ty.clone(),
                    init: Some(c_value),
                });
                let c_default = self.lower_expr_expecting(default, &payload, pre_stmts);
                let out = self.fresh_temp();
                pre_stmts.push(CStmt::VarDecl {
                    name: out.clone(),
                    ty: payload,
                    init: Some(c_default),
                });
                pre_stmts.push(CStmt::If {
                    cond: CExpr::Field {
                        base: Box::new(CExpr::Ident(held.clone())),
                        field: flag.to_string(),
                    },
                    then: vec![CStmt::Assign {
                        lhs: CExpr::Ident(out.clone()),
                        rhs: CExpr::Field {
                            base: Box::new(CExpr::Ident(held)),
                            field: field.to_string(),
                        },
                    }],
                    else_: None,
                });
                CExpr::Ident(out)
            }

            ast::Expr::StructLit { name, fields, .. } => {
                // Struct literal: Point { x: 10, y: 20 }
                // Lowers to: (Point){ .x = 10, .y = 20 }
                // A field initializer followed by one that hoisted a
                // call is captured first, as for call arguments.
                let c_name = self.resolve_ident(name);
                let field_types = self.struct_fields.get(&c_name).cloned().unwrap_or_default();
                let lowered: Vec<(CExpr, Vec<CStmt>)> = fields
                    .iter()
                    .map(|f| {
                        let c_field = c_field_name(&f.name);
                        let ty = field_types
                            .iter()
                            .find(|(n, _)| *n == c_field)
                            .map(|(_, t)| t.clone())
                            .unwrap_or(CType::Void);
                        let mut field_pre = Vec::new();
                        let mut c = self.lower_expr_expecting(&f.value, &ty, &mut field_pre);
                        if let Some(alias) = self.flow_alias(&f.value) {
                            c = self.refine_flow(&alias, &f.value, c, ty, &mut field_pre);
                        }
                        (c, field_pre)
                    })
                    .collect();
                let operands = fields
                    .iter()
                    .zip(lowered)
                    .map(|(f, (c, field_pre))| (&f.value, c, field_pre))
                    .collect();
                let c_fields: Vec<(String, CExpr)> = fields
                    .iter()
                    .map(|f| c_field_name(&f.name))
                    .zip(self.sequence_operands(operands, pre_stmts))
                    .collect();

                // An array field can't be initialized from another array
                // in a compound literal: build the struct in a temporary
                // without it, then copy the array in (#153).
                let is_array = |f: &str| {
                    matches!(
                        field_types.iter().find(|(n, _)| n == f),
                        Some((_, CType::Array(..)))
                    )
                };
                if c_fields.iter().any(|(f, _)| is_array(f)) {
                    let (arrays, scalars): (Vec<_>, Vec<_>) =
                        c_fields.into_iter().partition(|(f, _)| is_array(f));
                    let tmp = self.fresh_temp();
                    let ty = CType::Named(c_name);
                    self.var_types.insert(tmp.clone(), ty.clone());
                    pre_stmts.push(CStmt::VarDecl {
                        name: tmp.clone(),
                        ty: ty.clone(),
                        init: Some(CExpr::Compound {
                            ty,
                            fields: scalars,
                        }),
                    });
                    for (f, value) in arrays {
                        let fty = field_types
                            .iter()
                            .find(|(n, _)| *n == f)
                            .map(|(_, t)| t.clone())
                            .unwrap_or(CType::Void);
                        pre_stmts.push(array_copy(
                            CExpr::Field {
                                base: Box::new(CExpr::Ident(tmp.clone())),
                                field: f,
                            },
                            value,
                            &fty,
                        ));
                    }
                    return CExpr::Ident(tmp);
                }

                CExpr::Compound {
                    ty: CType::Named(c_name),
                    fields: c_fields,
                }
            }

            ast::Expr::Quant {
                kind,
                var,
                lo,
                hi,
                body,
                ..
            } => self.lower_quant(*kind, var, lo, hi, body, pre_stmts),

            ast::Expr::ArrayLit { elems, count, .. } => {
                let ty = self.infer_expr_type(expr);
                self.lower_array_lit(elems, count.is_some(), ty, pre_stmts)
            }
            ast::Expr::SubSlice { base, lo, hi, span } => {
                self.lower_sub_slice(base, lo, hi, span, pre_stmts)
            }

            _ => {
                // TODO: Handle other expressions
                CExpr::Ident("/* TODO */".to_string())
            }
        }
    }

    /// `forall(i in lo..hi, body)` / `exists(..)` (RFC 0012) as a loop, in
    /// `pre_stmts`, that leaves the answer in a fresh `bool`:
    ///
    /// ```c
    /// T lo_ = lo; T hi_ = hi; bool q = true;      /* false for exists */
    /// T i_ = lo_;
    /// while (i_ < hi_) {
    ///     /* the body's checks */
    ///     if (!(body)) { q = false; break; }      /* if (body) { q = true; ... } */
    ///     i_ = i_ + 1;
    /// }
    /// ```
    ///
    /// The bounds are evaluated once, left to right; the body runs for
    /// `i = lo, lo + 1, ...` until it decides the answer, so it costs
    /// O(hi - lo) evaluations. `i_ < hi_` means `i_ + 1` never overflows.
    /// `i` has the type the typechecker gives the range: a non-literal
    /// bound's, else `usize`.
    fn lower_quant(
        &mut self,
        kind: ast::QuantKind,
        var: &str,
        lo: &ast::Expr,
        hi: &ast::Expr,
        body: &ast::Expr,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        let ty = [lo, hi]
            .into_iter()
            .filter(|b| crate::typecheck::literal_value(b).is_none())
            .map(|b| self.infer_expr_type(b))
            .find(|t| !matches!(t, CType::Void))
            .unwrap_or(CType::SizeT);
        let n = self.fresh_temp();
        let lo_name = format!("{}_lo", n);
        let hi_name = format!("{}_hi", n);
        let i_name = format!("{}_{}", n, var);
        let c_lo = self.lower_expr(lo, pre_stmts);
        pre_stmts.push(CStmt::VarDecl {
            name: lo_name.clone(),
            ty: ty.clone(),
            init: Some(CExpr::Cast {
                ty: ty.clone(),
                expr: Box::new(c_lo),
            }),
        });
        let c_hi = self.lower_expr(hi, pre_stmts);
        pre_stmts.push(CStmt::VarDecl {
            name: hi_name.clone(),
            ty: ty.clone(),
            init: Some(CExpr::Cast {
                ty: ty.clone(),
                expr: Box::new(c_hi),
            }),
        });
        let forall = kind == ast::QuantKind::Forall;
        pre_stmts.push(CStmt::VarDecl {
            name: n.clone(),
            ty: CType::Bool,
            init: Some(CExpr::BoolLit(forall)),
        });
        // The body names the variable `i_name`, which C spells as any
        // other local's name.
        let i_c = c_local_name(&i_name);
        pre_stmts.push(CStmt::VarDecl {
            name: i_c.clone(),
            ty: ty.clone(),
            init: Some(CExpr::Ident(lo_name)),
        });
        // The body reads the variable under its own C name.
        let renamed = rename_ident(body, var, &i_name);
        let prev = self.var_types.insert(i_name.clone(), ty.clone());
        let mut loop_body = Vec::new();
        let c_body = self.lower_expr(&renamed, &mut loop_body);
        match prev {
            Some(t) => {
                self.var_types.insert(i_name.clone(), t);
            }
            None => {
                self.var_types.remove(&i_name);
            }
        }
        let decided = if forall {
            CExpr::Unary {
                op: CUnaryOp::Not,
                operand: Box::new(CExpr::Paren(Box::new(c_body))),
            }
        } else {
            c_body
        };
        loop_body.push(CStmt::If {
            cond: decided,
            then: vec![
                CStmt::Assign {
                    lhs: CExpr::Ident(n.clone()),
                    rhs: CExpr::BoolLit(!forall),
                },
                CStmt::Break,
            ],
            else_: None,
        });
        loop_body.push(CStmt::Assign {
            lhs: CExpr::Ident(i_c.clone()),
            rhs: CExpr::Cast {
                ty: ty.clone(),
                expr: Box::new(CExpr::Binary {
                    op: CBinOp::Add,
                    lhs: Box::new(CExpr::Ident(i_c.clone())),
                    rhs: Box::new(CExpr::IntLit("1".to_string())),
                }),
            },
        });
        pre_stmts.push(CStmt::While {
            cond: CExpr::Binary {
                op: CBinOp::Lt,
                lhs: Box::new(CExpr::Ident(i_c)),
                rhs: Box::new(CExpr::Ident(hi_name)),
            },
            body: loop_body,
        });
        CExpr::Ident(n)
    }

    fn lower_type(&self, ty: &ast::TypeExpr) -> CType {
        match ty {
            ast::TypeExpr::Primitive(p) => match p {
                ast::PrimitiveType::I8 => CType::Int8,
                ast::PrimitiveType::I16 => CType::Int16,
                ast::PrimitiveType::I32 => CType::Int32,
                ast::PrimitiveType::I64 => CType::Int64,
                ast::PrimitiveType::U8 => CType::UInt8,
                ast::PrimitiveType::U16 => CType::UInt16,
                ast::PrimitiveType::U32 => CType::UInt32,
                ast::PrimitiveType::U64 => CType::UInt64,
                ast::PrimitiveType::F32 => CType::Float,
                ast::PrimitiveType::F64 => CType::Double,
                ast::PrimitiveType::F32Ieee => CType::FloatIeee,
                ast::PrimitiveType::F64Ieee => CType::DoubleIeee,
                ast::PrimitiveType::Bool => CType::Bool,
                ast::PrimitiveType::Usize => CType::SizeT,
                ast::PrimitiveType::Isize => CType::PtrDiffT,
            },
            ast::TypeExpr::Void => CType::Void,
            ast::TypeExpr::Named(name) => CType::Named(self.resolve_ident(name)),

            // Immutable references -> const T*
            ast::TypeExpr::Ref(inner) | ast::TypeExpr::Raw(inner) => {
                CType::ConstPtr(Box::new(self.lower_type(inner)))
            }

            // Mutable references -> T*
            ast::TypeExpr::Mref(inner) | ast::TypeExpr::Rawm(inner) => {
                CType::Ptr(Box::new(self.lower_type(inner)))
            }

            // Owning pointer -> T* (lifetime management is future work)
            ast::TypeExpr::Own(inner) => CType::Ptr(Box::new(self.lower_type(inner))),

            // Slice -> fc_slice_T struct
            ast::TypeExpr::Slice(inner) => CType::Slice(Box::new(self.lower_type(inner))),

            // Array with evaluated size
            ast::TypeExpr::Arr(elem, size_expr) => {
                let size = self.eval_const_size(size_expr);
                CType::Array(Box::new(self.lower_type(elem)), size)
            }

            // Optional type: opt(T) -> fc_opt_T struct
            ast::TypeExpr::Opt(inner) => CType::Opt(Box::new(self.lower_type(inner))),

            // Result type: res(T, E) -> fc_res_T_E struct
            ast::TypeExpr::Res(ok_ty, err_ty) => CType::Res(
                Box::new(self.lower_type(ok_ty)),
                Box::new(self.lower_type(err_ty)),
            ),

            // Function pointer: lowered to CType::FnPtr; the emitter
            // synthesizes a typedef so this can be used wherever a
            // regular named type works (variable decls, parameters,
            // struct fields).
            ast::TypeExpr::Fn {
                is_unsafe: _,
                params,
                ret,
            } => CType::FnPtr {
                params: params.iter().map(|p| self.lower_type(p)).collect(),
                ret: Box::new(self.lower_type(ret)),
            },

            // TODO: Handle Fn types
            _ => CType::Void,
        }
    }

    /// Lower a constant expression (switch `case` label, compared with a
    /// value of type `ty`) to C. References to `const` items are folded to
    /// their values so the label is a C integer constant expression.
    fn lower_const_expr(&self, expr: &ast::ConstExpr, ty: &CType) -> CExpr {
        self.lower_const_expr_in(expr, ty, &self.module_path, 0)
    }

    /// Lower a constant expression of type `ty` appearing in module
    /// `path`, folding every reference to another `const` into that
    /// const's (cast) value. Narrow arithmetic is at its type's width, as
    /// in a body (#149). Recursion depth is bounded in case the resolver
    /// ever lets a const cycle through.
    fn lower_const_expr_in(
        &self,
        expr: &ast::ConstExpr,
        ty: &CType,
        path: &[String],
        depth: usize,
    ) -> CExpr {
        // The type of this node: its own when it says, else the context's.
        let ty = match self.const_expr_type(expr, path) {
            CType::Void => ty.clone(),
            own => own,
        };
        // Integer and `bool` arithmetic is evaluated by fastC, with the
        // body's rules, and emitted as its value (#163): C's rules differ
        // (`1 << 40` in `int` is undefined).
        if const_needs_fold(expr)
            && let Some(v) = self.fold_const(expr, &ty, path)
        {
            return v;
        }
        let rec = |e: &ast::ConstExpr, t: &CType| self.lower_const_expr_in(e, t, path, depth);
        match expr {
            ast::ConstExpr::IntLit(n) => CExpr::IntLit(n.to_string()),
            ast::ConstExpr::FloatLit(n) => CExpr::FloatLit(format!("{:?}", n)),
            ast::ConstExpr::BoolLit(b) => CExpr::BoolLit(*b),
            ast::ConstExpr::Ident(name) => match self.lookup_const(name, path) {
                // A table named in another table: its initializer list (C
                // can't cast to an array type).
                Some(info) if depth < 64 && matches!(info.ty, CType::Array(..)) => {
                    self.lower_const_expr_in(&info.value, &info.ty, &info.module_path, depth + 1)
                }
                Some(info) if depth < 64 => CExpr::Cast {
                    ty: info.ty.clone(),
                    expr: Box::new(CExpr::Paren(Box::new(self.lower_const_expr_in(
                        &info.value,
                        &info.ty,
                        &info.module_path,
                        depth + 1,
                    )))),
                },
                Some(info) => CExpr::Ident(info.c_name.clone()),
                None => CExpr::Ident(self.resolve_ident(name)),
            },
            ast::ConstExpr::Binary { op, lhs, rhs } => {
                use ast::BinOp as B;
                // A comparison's operands have their own type.
                let operand_ty = match op {
                    B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge => {
                        match self.const_expr_type(lhs, path) {
                            CType::Void => self.const_expr_type(rhs, path),
                            t => t,
                        }
                    }
                    _ => ty.clone(),
                };
                let (l, r) = (rec(lhs, &operand_ty), rec(rhs, &operand_ty));
                match op {
                    B::Add | B::Sub | B::Mul | B::Shl => {
                        narrow_arith(self.lower_binop(*op), l, r, &ty)
                    }
                    _ => CExpr::Binary {
                        op: self.lower_binop(*op),
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                    },
                }
            }
            ast::ConstExpr::Unary { op, operand } => {
                let e = CExpr::Unary {
                    op: self.lower_unaryop(*op),
                    operand: Box::new(rec(operand, &ty)),
                };
                match op {
                    ast::UnaryOp::Neg | ast::UnaryOp::BitNot => narrow_cast(e, &ty),
                    ast::UnaryOp::Not => e,
                }
            }
            ast::ConstExpr::Paren(inner) => CExpr::Paren(Box::new(rec(inner, &ty))),
            ast::ConstExpr::Cast { ty: to, expr } => {
                let to = self.lower_type(to);
                // The operand's type is its own (a literal's is unknown).
                let from = self.const_expr_type(expr, path);
                CExpr::Cast {
                    expr: Box::new(rec(expr, &from)),
                    ty: to,
                }
            }
            ast::ConstExpr::CStr(s) => CExpr::Cast {
                ty: CType::ConstPtr(Box::new(CType::UInt8)),
                expr: Box::new(CExpr::StringLit(s.clone())),
            },
            ast::ConstExpr::Bytes(s) => self.bytes_slice(s),
            // A constant table (RFC 0022): a C initializer list, each
            // element at the element type.
            ast::ConstExpr::Array { elems, count } => {
                let elem_ty = match &ty {
                    CType::Array(t, _) => (**t).clone(),
                    _ => CType::Void,
                };
                match count {
                    Some(n) => {
                        let n = self.eval_const_size(n);
                        let v = elems
                            .first()
                            .map(|e| rec(e, &elem_ty))
                            .unwrap_or(CExpr::IntLit("0".to_string()));
                        CExpr::InitList(vec![v; n])
                    }
                    None => CExpr::InitList(elems.iter().map(|e| rec(e, &elem_ty)).collect()),
                }
            }
            ast::ConstExpr::Embed(e) => self.embed_slice(e, &ty),
        }
    }

    /// `expr`'s value at type `ty`, evaluated with fastC's rules, as a C
    /// literal; `None` when fastC doesn't evaluate it (or it is an error,
    /// which `consteval::check_file` reported for a `const`).
    fn fold_const(&self, expr: &ast::ConstExpr, ty: &CType, path: &[String]) -> Option<CExpr> {
        use ast::PrimitiveType as P;
        let prim = match ty {
            CType::Bool => P::Bool,
            CType::Int8 => P::I8,
            CType::Int16 => P::I16,
            CType::Int32 => P::I32,
            CType::Int64 => P::I64,
            CType::UInt8 => P::U8,
            CType::UInt16 => P::U16,
            CType::UInt32 => P::U32,
            CType::UInt64 => P::U64,
            CType::SizeT => P::Usize,
            CType::PtrDiffT => P::Isize,
            _ => return None,
        };
        match self
            .const_table
            .eval(expr, &ast::TypeExpr::Primitive(prim), path)
        {
            Ok(Some(crate::consteval::Value::Bool(b))) => Some(CExpr::BoolLit(b)),
            Ok(Some(crate::consteval::Value::Int(v))) => Some(c_int_literal(v)),
            _ => None,
        }
    }

    /// The type of a constant expression where it says (a `const`, a cast,
    /// or arithmetic on one); `Void` for a bare literal.
    fn const_expr_type(&self, expr: &ast::ConstExpr, path: &[String]) -> CType {
        use ast::BinOp as B;
        match expr {
            ast::ConstExpr::Ident(name) => self
                .lookup_const(name, path)
                .map_or(CType::Void, |info| info.ty.clone()),
            ast::ConstExpr::Cast { ty, .. } => self.lower_type(ty),
            ast::ConstExpr::Paren(inner) => self.const_expr_type(inner, path),
            ast::ConstExpr::Unary {
                op: ast::UnaryOp::Not,
                ..
            }
            | ast::ConstExpr::BoolLit(_) => CType::Bool,
            ast::ConstExpr::Unary { operand, .. } => self.const_expr_type(operand, path),
            ast::ConstExpr::Binary { op, lhs, rhs } => match op {
                B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge | B::And | B::Or => CType::Bool,
                _ => match self.const_expr_type(lhs, path) {
                    CType::Void => self.const_expr_type(rhs, path),
                    t => t,
                },
            },
            _ => CType::Void,
        }
    }

    /// Evaluate a constant expression to a usize (for array sizes).
    /// The typechecker has already validated the expression; anything
    /// that still doesn't fold (or is negative) is a compiler bug, so it
    /// is reported as an internal error rather than emitted as bad C.
    fn eval_const_size(&self, expr: &ast::ConstExpr) -> usize {
        match self.eval_const_int(expr, &self.module_path, 0) {
            Some(n) if n >= 0 => n as usize,
            _ => panic!("internal error: array size did not fold to a non-negative integer"),
        }
    }

    /// Fold an integer constant expression, following `const`
    /// references. `None` when it isn't an integer constant.
    fn eval_const_int(&self, expr: &ast::ConstExpr, path: &[String], depth: usize) -> Option<i128> {
        if depth > 64 {
            return None;
        }
        let rec = |e: &ast::ConstExpr| self.eval_const_int(e, path, depth);
        match expr {
            ast::ConstExpr::IntLit(n) => Some(*n),
            ast::ConstExpr::Paren(inner) => rec(inner),
            ast::ConstExpr::Cast { expr, .. } => rec(expr),
            ast::ConstExpr::Ident(name) => {
                let info = self.lookup_const(name, path)?;
                self.eval_const_int(&info.value, &info.module_path, depth + 1)
            }
            ast::ConstExpr::Binary { op, lhs, rhs } => {
                let l = rec(lhs)?;
                let r = rec(rhs)?;
                match op {
                    ast::BinOp::Add => l.checked_add(r),
                    ast::BinOp::Sub => l.checked_sub(r),
                    ast::BinOp::Mul => l.checked_mul(r),
                    ast::BinOp::Div => l.checked_div(r),
                    ast::BinOp::Rem => l.checked_rem(r),
                    ast::BinOp::Shl => u32::try_from(r).ok().and_then(|r| l.checked_shl(r)),
                    ast::BinOp::Shr => u32::try_from(r).ok().and_then(|r| l.checked_shr(r)),
                    ast::BinOp::BitAnd => Some(l & r),
                    ast::BinOp::BitOr => Some(l | r),
                    ast::BinOp::BitXor => Some(l ^ r),
                    _ => None,
                }
            }
            ast::ConstExpr::Unary { op, operand } => {
                let v = rec(operand)?;
                match op {
                    ast::UnaryOp::Neg => v.checked_neg(),
                    ast::UnaryOp::BitNot => Some(!v),
                    ast::UnaryOp::Not => None,
                }
            }
            _ => None,
        }
    }

    fn lower_binop(&self, op: ast::BinOp) -> CBinOp {
        match op {
            ast::BinOp::Add => CBinOp::Add,
            ast::BinOp::Sub => CBinOp::Sub,
            ast::BinOp::Mul => CBinOp::Mul,
            ast::BinOp::Div => CBinOp::Div,
            ast::BinOp::Rem => CBinOp::Mod,
            ast::BinOp::Eq => CBinOp::Eq,
            ast::BinOp::Ne => CBinOp::Ne,
            ast::BinOp::Lt => CBinOp::Lt,
            ast::BinOp::Le => CBinOp::Le,
            ast::BinOp::Gt => CBinOp::Gt,
            ast::BinOp::Ge => CBinOp::Ge,
            ast::BinOp::And => CBinOp::And,
            ast::BinOp::Or => CBinOp::Or,
            ast::BinOp::BitAnd => CBinOp::BitAnd,
            ast::BinOp::BitOr => CBinOp::BitOr,
            ast::BinOp::BitXor => CBinOp::BitXor,
            ast::BinOp::Shl => CBinOp::Shl,
            ast::BinOp::Shr => CBinOp::Shr,
        }
    }

    fn lower_unaryop(&self, op: ast::UnaryOp) -> CUnaryOp {
        match op {
            ast::UnaryOp::Neg => CUnaryOp::Neg,
            ast::UnaryOp::Not => CUnaryOp::Not,
            ast::UnaryOp::BitNot => CUnaryOp::BitNot,
        }
    }

    /// Check if a CType is a signed integer type
    /// Is `e` a `Vec` (`Some(false)`) or a `Str` (`Some(true)`), or a
    /// pointer to one, whose length and elements a clause may read (RFC
    /// 0017)? Judged from the C struct: `Str`, or a `Vec_*` with the
    /// prelude vector's fields.
    fn container_kind(&self, e: &ast::Expr) -> Option<bool> {
        let name = match self.infer_expr_type(e) {
            CType::Named(n) => n,
            CType::Ptr(inner) | CType::ConstPtr(inner) => match *inner {
                CType::Named(n) => n,
                _ => return None,
            },
            _ => return None,
        };
        if name == crate::ast::STR_TYPE {
            return Some(true);
        }
        let fields = self.struct_fields.get(&name)?;
        let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
        (name.starts_with("Vec_") && names == ["data", "len", "cap"]).then_some(false)
    }

    fn is_signed_integer(ty: &CType) -> bool {
        matches!(
            ty,
            CType::Int8 | CType::Int16 | CType::Int32 | CType::Int64 | CType::PtrDiffT
        )
    }

    /// `u8` .. `u64` and `usize`, whose `+ - *` are checked since 1.6 (RFC
    /// 0033).
    fn is_unsigned_integer(ty: &CType) -> bool {
        matches!(
            ty,
            CType::UInt8 | CType::UInt16 | CType::UInt32 | CType::UInt64 | CType::SizeT
        )
    }

    /// An array literal (RFC 0022) of C type `ty` (`T[N]`), as a fresh
    /// local array: `T tmp[N] = {a, b};` when no element calls a function
    /// or is itself an array, else declared and filled element by element
    /// in order (C leaves the evaluation order of an initializer list
    /// unspecified). `[v; N]` evaluates `v` once.
    fn lower_array_lit(
        &mut self,
        elems: &[ast::Expr],
        repeat: bool,
        ty: CType,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        let CType::Array(elem_ty, n) = ty.clone() else {
            return CExpr::Ident("/* unknown array literal type */".to_string());
        };
        let tmp = self.fresh_temp();
        self.var_types.insert(tmp.clone(), ty.clone());
        let elem_is_array = matches!(*elem_ty, CType::Array(..));
        // `tmp[index] = v;` (a copy for an array element).
        let store = |index: CExpr, v: CExpr| {
            let slot = CExpr::Index {
                base: Box::new(CExpr::Ident(tmp.clone())),
                index: Box::new(index),
            };
            if elem_is_array {
                array_copy(slot, v, &elem_ty)
            } else {
                CStmt::Assign { lhs: slot, rhs: v }
            }
        };
        if repeat {
            let value = &elems[0];
            let c = self.lower_expr_expecting(value, &elem_ty, pre_stmts);
            if !elem_is_array && matches!(&c, CExpr::IntLit(v) if v == "0") {
                pre_stmts.push(CStmt::VarDecl {
                    name: tmp.clone(),
                    ty,
                    init: Some(CExpr::InitList(vec![CExpr::IntLit("0".to_string())])),
                });
                return CExpr::Ident(tmp);
            }
            let c = if elem_is_array {
                c
            } else {
                self.capture_value(value, c, Some((*elem_ty).clone()), pre_stmts)
            };
            pre_stmts.push(CStmt::VarDecl {
                name: tmp.clone(),
                ty,
                init: None,
            });
            // `size_t i = 0; while (i < N) { tmp[i] = v; i = i + 1; }`
            let i = self.fresh_temp();
            pre_stmts.push(CStmt::VarDecl {
                name: i.clone(),
                ty: CType::SizeT,
                init: Some(CExpr::IntLit("0".to_string())),
            });
            pre_stmts.push(CStmt::While {
                cond: CExpr::Binary {
                    op: CBinOp::Lt,
                    lhs: Box::new(CExpr::Ident(i.clone())),
                    rhs: Box::new(CExpr::IntLit(n.to_string())),
                },
                body: vec![
                    store(CExpr::Ident(i.clone()), c),
                    CStmt::Assign {
                        lhs: CExpr::Ident(i.clone()),
                        rhs: CExpr::Binary {
                            op: CBinOp::Add,
                            lhs: Box::new(CExpr::Ident(i.clone())),
                            rhs: Box::new(CExpr::IntLit("1".to_string())),
                        },
                    },
                ],
            });
            return CExpr::Ident(tmp);
        }
        let mut lowered = Vec::with_capacity(elems.len());
        let mut plain = !elem_is_array;
        for e in elems {
            let mut pre = Vec::new();
            let c = self.lower_expr_expecting(e, &elem_ty, &mut pre);
            if !pre.is_empty() || expr_calls_user_fn(&c) {
                plain = false;
            }
            lowered.push((c, pre));
        }
        if plain {
            pre_stmts.push(CStmt::VarDecl {
                name: tmp.clone(),
                ty,
                init: Some(CExpr::InitList(
                    lowered.into_iter().map(|(c, _)| c).collect(),
                )),
            });
            return CExpr::Ident(tmp);
        }
        pre_stmts.push(CStmt::VarDecl {
            name: tmp.clone(),
            ty,
            init: None,
        });
        for (i, (c, pre)) in lowered.into_iter().enumerate() {
            pre_stmts.extend(pre);
            pre_stmts.push(store(CExpr::IntLit(i.to_string()), c));
        }
        CExpr::Ident(tmp)
    }

    /// `at(base, lo..hi)` (RFC 0022): the slice `{ data + lo, hi - lo }`
    /// over a slice or an array, after the check `lo <= hi <= len` (left
    /// out when discharge proved it, as a bounds check).
    fn lower_sub_slice(
        &mut self,
        base: &ast::Expr,
        lo: &ast::Expr,
        hi: &ast::Expr,
        span: &ast::Span,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        let base_ty = self.infer_expr_type(base);
        let (elem, len_detail) = match &base_ty {
            CType::Slice(t) => ((**t).clone(), self.slice_len_detail(base)),
            CType::Array(t, n) => ((**t).clone(), Some(format!("len {}", n))),
            _ => return CExpr::Ident("/* unknown sub-slice base */".to_string()),
        };
        let checked = !self.in_unsafe
            && !self.safety_check_removed(
                crate::discharge::ObligationKind::Bounds,
                span,
                len_detail,
            );
        // The base, then `lo`, then `hi`, each evaluated once.
        let mut base_pre = Vec::new();
        let c_base = self.lower_expr(base, &mut base_pre);
        // The elements' address: an array decays to it.
        let (data, len) = match &base_ty {
            CType::Array(_, n) => (c_base, CExpr::IntLit(n.to_string())),
            _ => {
                let c_base = if self.has_side_effects(base) || !self.is_stable(base) {
                    self.capture_value(base, c_base, Some(base_ty.clone()), &mut base_pre)
                } else {
                    c_base
                };
                (
                    CExpr::Field {
                        base: Box::new(c_base.clone()),
                        field: "data".to_string(),
                    },
                    CExpr::Field {
                        base: Box::new(c_base),
                        field: "len".to_string(),
                    },
                )
            }
        };
        let data = match &base_ty {
            CType::Array(..) if !self.is_stable(base) => {
                let ptr = self.fresh_temp();
                base_pre.push(CStmt::VarDecl {
                    name: ptr.clone(),
                    ty: CType::Ptr(Box::new(elem.clone())),
                    init: Some(data),
                });
                CExpr::Ident(ptr)
            }
            _ => data,
        };
        let mut lo_pre = Vec::new();
        let c_lo = self.lower_expr_expecting(lo, &CType::SizeT, &mut lo_pre);
        let mut hi_pre = Vec::new();
        let c_hi = self.lower_expr_expecting(hi, &CType::SizeT, &mut hi_pre);
        pre_stmts.extend(base_pre);
        let mut bounds =
            self.sequence_operands(vec![(lo, c_lo, lo_pre), (hi, c_hi, hi_pre)], pre_stmts);
        let c_hi = bounds.pop().unwrap_or(CExpr::IntLit("0".to_string()));
        let c_lo = bounds.pop().unwrap_or(CExpr::IntLit("0".to_string()));
        // Each bound is read twice (the check, the slice): a value a call
        // could change is read once, into a temporary.
        let c_lo = if self.is_stable(lo) && !self.has_side_effects(lo) {
            c_lo
        } else {
            self.capture_value(lo, c_lo, Some(CType::SizeT), pre_stmts)
        };
        let c_hi = if self.is_stable(hi) && !self.has_side_effects(hi) {
            c_hi
        } else {
            self.capture_value(hi, c_hi, Some(CType::SizeT), pre_stmts)
        };
        if checked {
            // `if (lo > hi || hi > len) fc_trap();`, leaving out a
            // comparison of a value with itself (`at(s, i..s.len)`), which
            // can't fail and which C compilers warn about.
            let same = |a: &CExpr, b: &CExpr| format!("{:?}", a) == format!("{:?}", b);
            let mut parts = Vec::new();
            let zero = |e: &CExpr| match e {
                CExpr::IntLit(v) => v == "0",
                CExpr::Cast { expr, .. } => matches!(&**expr, CExpr::IntLit(v) if v == "0"),
                _ => false,
            };
            if !same(&c_lo, &c_hi) && !zero(&c_lo) {
                parts.push(CExpr::Binary {
                    op: CBinOp::Gt,
                    lhs: Box::new(c_lo.clone()),
                    rhs: Box::new(c_hi.clone()),
                });
            }
            if !same(&c_hi, &len) {
                parts.push(CExpr::Binary {
                    op: CBinOp::Gt,
                    lhs: Box::new(c_hi.clone()),
                    rhs: Box::new(len),
                });
            }
            let cond = parts.into_iter().reduce(|a, b| CExpr::Binary {
                op: CBinOp::Or,
                lhs: Box::new(a),
                rhs: Box::new(b),
            });
            if let Some(cond) = cond {
                pre_stmts.push(CStmt::If {
                    cond,
                    then: vec![CStmt::Expr(CExpr::Call {
                        func: Box::new(CExpr::Ident("fc_trap".to_string())),
                        args: vec![],
                    })],
                    else_: None,
                });
            }
        }
        CExpr::Compound {
            ty: CType::Slice(Box::new(elem)),
            fields: vec![
                (
                    "data".to_string(),
                    CExpr::Binary {
                        op: CBinOp::Add,
                        lhs: Box::new(data),
                        rhs: Box::new(c_lo.clone()),
                    },
                ),
                (
                    "len".to_string(),
                    CExpr::Binary {
                        op: CBinOp::Sub,
                        lhs: Box::new(c_hi),
                        rhs: Box::new(c_lo),
                    },
                ),
            ],
        }
    }

    /// `become f(args);` (RFC 0024). The checks of `crate::tailcall` hold:
    /// `f` is a fastC function with this function's parameter and return
    /// types, no `defer` is pending, and no argument points into this
    /// frame. A call to this function itself assigns the parameters (from
    /// temporaries, so every argument reads the old values) and jumps back
    /// to the entry, on every C compiler; any other call is a C `return`
    /// marked `musttail`. No `@ensures` check runs here: the frame is gone
    /// when the callee returns, so `crate::tailcall::ensures_gate` requires
    /// the function's `@ensures` to be proven.
    fn lower_become(&mut self, value: &ast::Expr) -> Vec<CStmt> {
        let mut pre = Vec::new();
        let ret_ty = self.current_return_type.clone().unwrap_or(CType::Void);
        let call = self.lower_expr_expecting(value, &ret_ty, &mut pre);
        let CExpr::Call { func, args } = call else {
            panic!("internal error: `become` lowered to something other than a call");
        };
        let own = self.current_c_fn.clone();
        match (func.as_ref(), own) {
            (CExpr::Ident(callee), Some((own, params))) if *callee == own => {
                let mut temps = Vec::with_capacity(args.len());
                for (arg, p) in args.into_iter().zip(&params) {
                    let tmp = self.fresh_temp();
                    pre.push(CStmt::VarDecl {
                        name: tmp.clone(),
                        ty: p.ty.clone(),
                        init: Some(arg),
                    });
                    temps.push(tmp);
                }
                for (tmp, p) in temps.into_iter().zip(&params) {
                    pre.push(CStmt::Assign {
                        lhs: CExpr::Ident(p.name.clone()),
                        rhs: CExpr::Ident(tmp),
                    });
                }
                pre.push(CStmt::Goto(TAIL_ENTRY.to_string()));
                self.tail_entry_used = true;
                vec![CStmt::Block(pre)]
            }
            _ => {
                self.needs_musttail = true;
                pre.push(CStmt::TailCall {
                    call: CExpr::Call { func, args },
                    void: matches!(ret_ty, CType::Void),
                });
                pre
            }
        }
    }

    fn fresh_temp(&mut self) -> String {
        let name = format!("__tmp{}", self.temp_counter);
        self.temp_counter += 1;
        name
    }
}

impl Default for Lower {
    fn default() -> Self {
        Self::new()
    }
}

/// Recursively rewrite the magic `result` ident inside an `@ensures`
/// expression to the captured C-side temp `__ensures_result`. Other
/// idents pass through unchanged. Done as an AST-level pass so the
/// existing `lower_expr` machinery can take the rewritten clause
/// without any new wiring — the temp name is just an opaque
/// identifier from its point of view.
/// J2 helper: return the span of any user statement variant.
/// Mirrors the explicit `span:` field present on every `ast::Stmt`
/// constructor. `Stmt::Block` borrows its inner block's span.
fn stmt_span(stmt: &ast::Stmt) -> crate::lexer::Span {
    use crate::ast::Stmt;
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::If { span, .. }
        | Stmt::IfLet { span, .. }
        | Stmt::Match { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Switch { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. }
        | Stmt::Defer { span, .. }
        | Stmt::Expr { span, .. }
        | Stmt::Discard { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::GhostLet { span, .. }
        | Stmt::Unsafe { span, .. } => span.clone(),
        Stmt::Block(b) => b.span.clone(),
    }
}

/// The statements of a `case` (or `default`) in a C `switch`. A
/// declaration directly under a label is not C11, and the cases of one
/// `switch` share a scope, so two cases that each declare the same name
/// (a `let`, or the `__ensures_result` of a `return` in a function with
/// an `@ensures`, #308) would redeclare it. A body that declares
/// anything gets a block of its own.
fn case_body(stmts: Vec<CStmt>) -> Vec<CStmt> {
    if stmts.iter().any(|s| matches!(s, CStmt::VarDecl { .. })) {
        vec![CStmt::Block(stmts)]
    } else {
        stmts
    }
}

/// The C name a type definition defines.
pub(crate) fn decl_name(d: &CDecl) -> &str {
    match d {
        CDecl::Struct { name, .. }
        | CDecl::Typedef { name, .. }
        | CDecl::Enum { name, .. }
        | CDecl::TaggedUnion { name, .. } => name,
    }
}

/// `if (!cond) { break; }`: the exit test of a loop whose condition is
/// evaluated inside the body.
fn loop_exit_unless(cond: CExpr) -> CStmt {
    CStmt::If {
        cond: CExpr::Unary {
            op: CUnaryOp::Not,
            operand: Box::new(cond),
        },
        then: vec![CStmt::Break],
        else_: None,
    }
}

/// True when the last real statement unconditionally leaves the block,
/// so emitting fall-through `defer` bodies after it would be dead code.
fn ends_with_jump(stmts: &[CStmt]) -> bool {
    matches!(
        stmts
            .iter()
            .rev()
            .find(|s| !matches!(s, CStmt::SourceMark { .. })),
        Some(CStmt::Return(_) | CStmt::Break | CStmt::Continue | CStmt::Goto(_))
    )
}

/// Does every path through `stmts` end in a `return` (syntactically: a
/// `return`, or an `if` / `if let` with an `else` whose branches all
/// return)? Used for the trap lowering adds at the end of a non-void body.
/// Does the C body end in a `return` (or a tail call, RFC 0024)? A body
/// a self tail call jumps back into is `label: { ... }`; its block counts.
fn ends_in_return(body: &[CStmt]) -> bool {
    let mut rest = body
        .iter()
        .rev()
        .filter(|s| !matches!(s, CStmt::SourceMark { .. }));
    match (rest.next(), rest.next()) {
        (Some(CStmt::Return(_) | CStmt::TailCall { .. }), _) => true,
        (Some(CStmt::Goto(l)), _) => l == TAIL_ENTRY,
        // A self tail call's block, and the body it jumps back into.
        (Some(CStmt::Block(inner)), Some(CStmt::Label(l))) if l == TAIL_ENTRY => {
            ends_in_return(inner)
        }
        (Some(CStmt::Block(inner)), _) => {
            matches!(inner.last(), Some(CStmt::Goto(l)) if l == TAIL_ENTRY)
        }
        _ => false,
    }
}

// Inside a switch, a break (including one in a conditional) can bypass
// a later return. Accept only a single return tree in each arm. A switch
// without a default still has an unmatched path for an out-of-range tag.
fn returning_case(stmts: &[ast::Stmt]) -> bool {
    match stmts {
        [ast::Stmt::Return { .. }] => true,
        [ast::Stmt::Block(b)] => returning_case(&b.stmts),
        [ast::Stmt::Switch { .. }] => always_returns(stmts),
        [
            ast::Stmt::If {
                then_block,
                else_block: Some(branch),
                ..
            },
        ] => {
            returning_case(&then_block.stmts)
                && match branch {
                    ast::ElseBranch::Else(b) => returning_case(&b.stmts),
                    ast::ElseBranch::ElseIf(s) => returning_case(std::slice::from_ref(s)),
                }
        }
        _ => false,
    }
}

fn always_returns(stmts: &[ast::Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        ast::Stmt::Return { .. } => true,
        ast::Stmt::Block(b) => always_returns(&b.stmts),
        ast::Stmt::Switch {
            cases,
            default: Some(default),
            ..
        } => returning_case(default) && cases.iter().all(|case| returning_case(&case.stmts)),
        ast::Stmt::If {
            then_block,
            else_block: Some(e),
            ..
        } => {
            always_returns(&then_block.stmts)
                && match e {
                    ast::ElseBranch::Else(b) => always_returns(&b.stmts),
                    ast::ElseBranch::ElseIf(s) => always_returns(std::slice::from_ref(&**s)),
                }
        }
        ast::Stmt::IfLet {
            then_block,
            else_block: Some(b),
            ..
        } => always_returns(&then_block.stmts) && always_returns(&b.stmts),
        // Exhaustive, so some arm runs (an `if let` without else may not).
        ast::Stmt::Match { arms, if_let, .. } => {
            (!*if_let || arms.len() == 2) && arms.iter().all(|a| always_returns(&a.body.stmts))
        }
        _ => false,
    })
}

/// True when `stmts` call a user function (anything but `fc_trap` and
/// the `__builtin_*` overflow helpers), i.e. hoisting them may have
/// moved a side effect ahead of an operand evaluated earlier.
fn stmts_call_user_fn(stmts: &[CStmt]) -> bool {
    stmts.iter().any(stmt_calls_user_fn)
}

/// True when evaluating `e` calls a user function (see
/// [`stmts_call_user_fn`]).
fn expr_calls_user_fn(e: &CExpr) -> bool {
    fn expr(e: &CExpr) -> bool {
        match e {
            CExpr::Call { func, args } => {
                let builtin = matches!(&**func, CExpr::Ident(n) if n == "fc_trap" || n == "fc_contract_fail" || n.starts_with("__builtin_"));
                !builtin || expr(func) || args.iter().any(expr)
            }
            CExpr::Binary { lhs, rhs, .. } => expr(lhs) || expr(rhs),
            CExpr::Unary { operand, .. } => expr(operand),
            CExpr::Field { base, .. } => expr(base),
            CExpr::Deref(e) | CExpr::AddrOf(e) | CExpr::Paren(e) => expr(e),
            CExpr::Index { base, index } => expr(base) || expr(index),
            CExpr::Cast { expr: e, .. } => expr(e),
            CExpr::Compound { fields, .. } => fields.iter().any(|(_, e)| expr(e)),
            CExpr::InitList(items) => items.iter().any(expr),
            CExpr::IntLit(_)
            | CExpr::FloatLit(_)
            | CExpr::BoolLit(_)
            | CExpr::StringLit(_)
            | CExpr::Ident(_)
            | CExpr::SizeOf(_) => false,
        }
    }
    expr(e)
}

fn stmt_calls_user_fn(s: &CStmt) -> bool {
    let expr = expr_calls_user_fn;
    let stmt = stmt_calls_user_fn;
    match s {
        CStmt::VarDecl { init, .. } => init.as_ref().is_some_and(expr),
        CStmt::Assign { lhs, rhs } => expr(lhs) || expr(rhs),
        CStmt::If { cond, then, else_ } => {
            expr(cond) || then.iter().any(stmt) || else_.iter().flatten().any(stmt)
        }
        CStmt::While { cond, body } => expr(cond) || body.iter().any(stmt),
        CStmt::For {
            init,
            cond,
            step,
            body,
        } => {
            init.as_deref().is_some_and(stmt)
                || cond.as_ref().is_some_and(expr)
                || step.as_ref().is_some_and(expr)
                || body.iter().any(stmt)
        }
        CStmt::Return(e) => e.as_ref().is_some_and(expr),
        CStmt::Expr(e) | CStmt::TailCall { call: e, .. } => expr(e),
        CStmt::Block(b) => b.iter().any(stmt),
        CStmt::Switch {
            expr: e,
            cases,
            default,
        } => {
            expr(e)
                || cases.iter().any(|(_, b)| b.iter().any(stmt))
                || default.iter().flatten().any(stmt)
        }
        CStmt::Goto(_)
        | CStmt::Label(_)
        | CStmt::Verbatim(_)
        | CStmt::Break
        | CStmt::Continue
        | CStmt::SourceMark { .. } => false,
    }
}

/// Record every local whose address is taken anywhere in `block`.
/// `memmove(dst, src, sizeof(T[N]))`: copy the array `src` into `dst`.
/// Both decay to element pointers; `memmove` because a fastC
/// assignment may copy an array onto itself.
fn array_copy(dst: CExpr, src: CExpr, ty: &CType) -> CStmt {
    CStmt::Expr(CExpr::Call {
        func: Box::new(CExpr::Ident("memmove".to_string())),
        args: vec![dst, src, CExpr::SizeOf(ty.clone())],
    })
}

fn collect_addr_taken_block(block: &ast::Block, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        collect_addr_taken_stmt(stmt, out);
    }
}

fn collect_addr_taken_stmt(stmt: &ast::Stmt, out: &mut HashSet<String>) {
    use ast::Stmt;
    match stmt {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => collect_addr_taken_expr(init, out),
        Stmt::Assert { cond, .. } => collect_addr_taken_expr(cond, out),
        Stmt::Assign { lhs, rhs, .. } => {
            collect_addr_taken_expr(lhs, out);
            collect_addr_taken_expr(rhs, out);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            collect_addr_taken_expr(cond, out);
            collect_addr_taken_block(then_block, out);
            match else_block {
                Some(ast::ElseBranch::Else(b)) => collect_addr_taken_block(b, out),
                Some(ast::ElseBranch::ElseIf(s)) => collect_addr_taken_stmt(s, out),
                None => {}
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_addr_taken_expr(scrutinee, out);
            for arm in arms {
                collect_addr_taken_block(&arm.body, out);
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            collect_addr_taken_expr(expr, out);
            collect_addr_taken_block(then_block, out);
            if let Some(b) = else_block {
                collect_addr_taken_block(b, out);
            }
        }
        Stmt::While { cond, body, .. } => {
            collect_addr_taken_expr(cond, out);
            collect_addr_taken_block(body, out);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            match init {
                Some(ast::ForInit::Let { init, .. }) => collect_addr_taken_expr(init, out),
                Some(ast::ForInit::Assign { lhs, rhs }) => {
                    collect_addr_taken_expr(lhs, out);
                    collect_addr_taken_expr(rhs, out);
                }
                Some(ast::ForInit::Call(e)) => collect_addr_taken_expr(e, out),
                None => {}
            }
            if let Some(c) = cond {
                collect_addr_taken_expr(c, out);
            }
            match step {
                Some(ast::ForStep::Assign { lhs, rhs }) => {
                    collect_addr_taken_expr(lhs, out);
                    collect_addr_taken_expr(rhs, out);
                }
                Some(ast::ForStep::Call(e)) => collect_addr_taken_expr(e, out),
                None => {}
            }
            collect_addr_taken_block(body, out);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            collect_addr_taken_expr(expr, out);
            for case in cases {
                for s in &case.stmts {
                    collect_addr_taken_stmt(s, out);
                }
            }
            for s in default.iter().flatten() {
                collect_addr_taken_stmt(s, out);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_addr_taken_expr(v, out);
            }
        }
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => collect_addr_taken_expr(expr, out),
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
            collect_addr_taken_block(body, out)
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn collect_addr_taken_expr(expr: &ast::Expr, out: &mut HashSet<String>) {
    use ast::Expr;
    /// The local a place expression is rooted in, if any.
    fn root(e: &Expr) -> Option<&str> {
        match e {
            Expr::Ident { name, .. } => Some(name),
            Expr::Field { base, .. } | Expr::At { base, .. } => root(base),
            Expr::Paren { inner, .. } => root(inner),
            _ => None,
        }
    }
    match expr {
        Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } => {
            if let Some(name) = root(operand) {
                out.insert(name.to_string());
            }
            collect_addr_taken_expr(operand, out);
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_addr_taken_expr(lhs, out);
            collect_addr_taken_expr(rhs, out);
        }
        Expr::Unary { operand, .. } | Expr::Deref { operand, .. } => {
            collect_addr_taken_expr(operand, out)
        }
        Expr::Paren { inner, .. } => collect_addr_taken_expr(inner, out),
        Expr::Call { callee, args, .. } => {
            collect_addr_taken_expr(callee, out);
            for a in args {
                collect_addr_taken_expr(a, out);
            }
        }
        Expr::Field { base, .. } => collect_addr_taken_expr(base, out),
        Expr::At { base, index, .. } => {
            collect_addr_taken_expr(base, out);
            collect_addr_taken_expr(index, out);
        }
        Expr::Cast { expr, .. } => collect_addr_taken_expr(expr, out),
        Expr::Some { value, .. }
        | Expr::Ok { value, .. }
        | Expr::Err { value, .. }
        | Expr::Is { value, .. }
        | Expr::IsVariant { value, .. } => collect_addr_taken_expr(value, out),
        Expr::UnwrapOr { value, default, .. } => {
            collect_addr_taken_expr(value, out);
            collect_addr_taken_expr(default, out);
        }
        Expr::IntFn { args, .. } => {
            for a in args {
                collect_addr_taken_expr(a, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for f in fields {
                collect_addr_taken_expr(&f.value, out);
            }
        }
        // Include sub-slice bounds, array elements and float builtins.
        // Missing an address here makes is_stable reorder mutable reads.
        _ => {
            for child in expr.children() {
                collect_addr_taken_expr(child, out);
            }
        }
    }
}

/// `expr` with every `result` renamed to the captured return value
/// (`__ensures_result`), in every kind of sub-expression (a float
/// builtin's operand included, RFC 0020).
fn rewrite_result_ident(expr: &ast::Expr) -> ast::Expr {
    use ast::Expr;
    match expr {
        Expr::Ident { name, span } if name == "result" => Expr::Ident {
            name: ENSURES_RESULT.to_string(),
            span: span.clone(),
        },
        // Its variable is never named `result` (the resolver refuses).
        q @ Expr::Quant { .. } => q.map_quant(rewrite_result_ident).expect("a quantifier"),
        other => other.map_children(rewrite_result_ident),
    }
}

/// `e` with every identifier `from` renamed `to`: a quantifier's
/// variable under its C name (RFC 0012). The resolver keeps a
/// quantifier's variable from shadowing any other name, so there is no
/// inner binding of `from` to respect.
fn rename_ident(e: &ast::Expr, from: &str, to: &str) -> ast::Expr {
    match e {
        ast::Expr::Ident { name, span } if name == from => ast::Expr::Ident {
            name: to.to_string(),
            span: span.clone(),
        },
        other => other.map_children(|x| rename_ident(x, from, to)),
    }
}

/// The VIR name of an integer C type (`i32`, `u64`), which a safety-check
/// obligation records as the type it was verified at.
fn vir_type_name(ty: &CType) -> Option<String> {
    Some(
        match ty {
            CType::Int8 => "type i8",
            CType::Int16 => "type i16",
            CType::Int32 => "type i32",
            CType::Int64 => "type i64",
            CType::UInt8 => "type u8",
            CType::UInt16 => "type u16",
            CType::UInt32 => "type u32",
            CType::UInt64 => "type u64",
            CType::SizeT => "type usize",
            // A float division's zero-divisor check (RFC 0020).
            CType::Float => "type f32",
            CType::Double => "type f64",
            _ => return None,
        }
        .to_string(),
    )
}

/// Is `ty` one of C's floating types (`float`, `double`)?
fn is_c_float(ty: &CType) -> bool {
    matches!(
        ty,
        CType::Float | CType::Double | CType::FloatIeee | CType::DoubleIeee
    )
}

/// Is `ty` an integer type (not `bool`)?
fn is_c_integer(ty: &CType) -> bool {
    matches!(
        ty,
        CType::Int8
            | CType::Int16
            | CType::Int32
            | CType::Int64
            | CType::UInt8
            | CType::UInt16
            | CType::UInt32
            | CType::UInt64
            | CType::SizeT
            | CType::PtrDiffT
    )
}

/// How discharge names the check of a float-to-integer conversion (RFC
/// 0020), `type i32 from f64`, to match the proven obligation against
/// lowering's own view of the types.
fn float_cast_detail(from: &CType, to: &CType) -> Option<String> {
    let to = vir_type_name(to)?;
    let from = match from {
        CType::Float => "f32",
        CType::Double => "f64",
        CType::FloatIeee => "f32ieee",
        CType::DoubleIeee => "f64ieee",
        _ => return None,
    };
    Some(format!("{} from {}", to, from))
}

/// `e` converted back to `ty` when C computes it in a wider type: C
/// promotes `int8_t`, `int16_t`, `uint8_t` and `uint16_t` operands to
/// `int`, and fastC arithmetic on them is at their own width (#149), so
/// every narrow result is converted back right away. (To an unsigned type
/// that wraps; to a signed one the value already fits, or the operation
/// trapped.)
fn narrow_cast(e: CExpr, ty: &CType) -> CExpr {
    if is_narrow(ty) {
        CExpr::Cast {
            ty: ty.clone(),
            expr: Box::new(e),
        }
    } else {
        e
    }
}

/// Does the constant expression compute anything (an operator other than
/// negating a literal)? Those are folded (#163); literals, references and
/// casts of them are emitted as before.
fn const_needs_fold(e: &ast::ConstExpr) -> bool {
    match e {
        ast::ConstExpr::Binary { .. } => true,
        ast::ConstExpr::Unary {
            op: ast::UnaryOp::Neg,
            operand,
        } => !matches!(**operand, ast::ConstExpr::IntLit(_)),
        ast::ConstExpr::Unary { .. } => true,
        ast::ConstExpr::Paren(inner) | ast::ConstExpr::Cast { expr: inner, .. } => {
            const_needs_fold(inner)
        }
        _ => false,
    }
}

/// The integer `v` as a C literal of a type that holds it.
fn c_int_literal(v: i128) -> CExpr {
    let text = if v >= 0 && v <= i32::MAX as i128 {
        v.to_string()
    } else if v == i32::MIN as i128 {
        // `-2147483648` negates `2147483648`, which MSVC types as
        // `unsigned long` (C4146, an error under `/WX`).
        "(-2147483647 - 1)".to_string()
    } else if v < 0 && v > i32::MIN as i128 {
        format!("({})", v)
    } else if v == i64::MIN as i128 {
        "(-9223372036854775807LL - 1)".to_string()
    } else if v >= i64::MIN as i128 && v <= i64::MAX as i128 {
        format!("{}LL", v)
    } else {
        format!("{}ULL", v)
    };
    CExpr::IntLit(text)
}

/// `e` without parentheses and `cast(T, ..)` wrappers.
fn strip_casts(e: &ast::Expr) -> &ast::Expr {
    match e {
        ast::Expr::Paren { inner, .. } => strip_casts(inner),
        ast::Expr::Cast { expr, .. } => strip_casts(expr),
        other => other,
    }
}

/// `i8` / `i16` / `u8` / `u16`: types C promotes to `int`.
fn is_narrow(ty: &CType) -> bool {
    matches!(
        ty,
        CType::Int8 | CType::Int16 | CType::UInt8 | CType::UInt16
    )
}

/// Unchecked `l op r` at type `ty`. A `u8` / `u16` result wraps at its
/// width; a `u16` product is computed in `uint32_t`, since `65535 * 65535`
/// overflows `int`, which is undefined (#148):
/// `((uint16_t)(((uint32_t)a) * ((uint32_t)b)))`.
fn narrow_arith(op: CBinOp, l: CExpr, r: CExpr, ty: &CType) -> CExpr {
    let wide = |e: CExpr| CExpr::Cast {
        ty: CType::UInt32,
        expr: Box::new(e),
    };
    let (l, r) = match (op, ty) {
        (CBinOp::Mul, CType::UInt16) => (wide(l), wide(r)),
        _ => (l, r),
    };
    narrow_cast(
        CExpr::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        },
        ty,
    )
}

/// The C name of the smallest value of a signed integer type.
/// The value of a divisor written as a constant: an integer literal,
/// negated or parenthesised, or `cast` to an integer type that holds the
/// value on every target (so the cast does not change it). `None` for
/// anything else.
fn literal_divisor(expr: &ast::Expr) -> Option<i128> {
    match expr {
        ast::Expr::IntLit { value, .. } => Some(*value),
        ast::Expr::Paren { inner, .. } => literal_divisor(inner),
        ast::Expr::Unary {
            op: ast::UnaryOp::Neg,
            operand,
            ..
        } => literal_divisor(operand)?.checked_neg(),
        ast::Expr::Cast { ty, expr, .. } => {
            let v = literal_divisor(expr)?;
            crate::consteval::Kind::of(ty)
                .is_some_and(|k| k.holds(v))
                .then_some(v)
        }
        _ => None,
    }
}

fn int_min(ty: &CType) -> Option<CExpr> {
    let name = match ty {
        CType::Int8 => "INT8_MIN",
        CType::Int16 => "INT16_MIN",
        CType::Int32 => "INT32_MIN",
        CType::Int64 => "INT64_MIN",
        CType::PtrDiffT => "PTRDIFF_MIN",
        _ => return None,
    };
    Some(CExpr::Ident(name.to_string()))
}

/// The C name of the largest value of a signed integer type.
fn int_max(ty: &CType) -> Option<CExpr> {
    let name = match ty {
        CType::Int8 => "INT8_MAX",
        CType::Int16 => "INT16_MAX",
        CType::Int32 => "INT32_MAX",
        CType::Int64 => "INT64_MAX",
        CType::PtrDiffT => "PTRDIFF_MAX",
        _ => return None,
    };
    Some(CExpr::Ident(name.to_string()))
}

/// The unsigned type of the same width as a signed integer type.
fn unsigned_of(ty: &CType) -> Option<CType> {
    Some(match ty {
        CType::Int8 => CType::UInt8,
        CType::Int16 => CType::UInt16,
        CType::Int32 => CType::UInt32,
        CType::Int64 => CType::UInt64,
        CType::PtrDiffT => CType::SizeT,
        _ => return None,
    })
}

/// The width in bits of an integer type, as a C expression (`size_t` and
/// `ptrdiff_t` vary by target).
fn int_width(ty: &CType) -> Option<CExpr> {
    let bits = match ty {
        CType::Int8 | CType::UInt8 => 8,
        CType::Int16 | CType::UInt16 => 16,
        CType::Int32 | CType::UInt32 => 32,
        CType::Int64 | CType::UInt64 => 64,
        CType::SizeT | CType::PtrDiffT => {
            return Some(CExpr::Binary {
                op: CBinOp::Mul,
                lhs: Box::new(CExpr::SizeOf(ty.clone())),
                rhs: Box::new(CExpr::IntLit("8".to_string())),
            });
        }
        _ => return None,
    };
    Some(CExpr::IntLit(bits.to_string()))
}

/// C name of the temp that captures a function's return value for its
/// `@ensures` checks.
const ENSURES_RESULT: &str = "__ensures_result";

/// The label a self tail call (`become`, RFC 0024) jumps back to.
const TAIL_ENTRY: &str = "fc_tail_entry";

/// A `const` item as seen by the lowering pass.
#[derive(Debug, Clone)]
struct ConstInfo {
    /// Emitted C name.
    c_name: String,
    ty: CType,
    value: ast::ConstExpr,
    /// Module the const is declared in; its initializer's names resolve
    /// from there.
    module_path: Vec<String>,
    /// At the root of the file being compiled ([`CConst::exported`]).
    exported: bool,
}

/// For a fastC byte-pointer type (`raw(u8)` / `rawm(u8)`, also `i8`),
/// the matching C `char` pointer type; `None` for everything else.
///
/// One more level is bridged too (#175): a pointer to a byte pointer
/// becomes the same pointer to a `char` pointer, qualifiers kept, so a
/// C `char **` parameter (`strtol`'s `endptr`, `getline`, `strsep`) is
/// declared `rawm(rawm(u8))` or `mref(rawm(u8))`, a `const char **` is
/// `rawm(raw(u8))`, and a `char *const *` (`execv`'s `argv`) is
/// `raw(rawm(u8))`.
/// The C type a fastC value is passed as through `...` (#181, RFC 0004),
/// when it differs from its own: C's default argument promotions, made
/// explicit and pinned to one spelling on every target. `None` passes the
/// value unchanged (`double`, `size_t`, `ptrdiff_t`, and anything the
/// type checker would have rejected).
///
/// | fastC | passed as |
/// |---|---|
/// | `bool`, `i8`, `i16`, `i32`, `u8`, `u16` | `int` |
/// | `u32` | `unsigned int` |
/// | `i64` / `u64` | `long long` / `unsigned long long` |
/// | `f32` | `double` |
/// | `raw(u8)` / `rawm(u8)` (and `i8`) | `const char *` / `char *` |
/// | any other `raw(T)` / `rawm(T)` | `void *` |
fn variadic_c_type(ty: &CType) -> Option<CType> {
    let named = |n: &str| Some(CType::Named(n.to_string()));
    match ty {
        CType::Bool | CType::Int8 | CType::Int16 | CType::Int32 | CType::UInt8 | CType::UInt16 => {
            named("int")
        }
        CType::UInt32 => named("unsigned int"),
        CType::Int64 => named("long long"),
        CType::UInt64 => named("unsigned long long"),
        CType::Float | CType::FloatIeee => Some(CType::Double),
        CType::ConstPtr(inner) | CType::Ptr(inner)
            if matches!(inner.as_ref(), CType::UInt8 | CType::Int8) =>
        {
            char_ptr_for(ty)
        }
        CType::ConstPtr(_) | CType::Ptr(_) => Some(CType::Ptr(Box::new(CType::Void))),
        _ => None,
    }
}

fn char_ptr_for(ty: &CType) -> Option<CType> {
    let is_byte = |t: &CType| matches!(t, CType::UInt8 | CType::Int8);
    let char_ty = || Box::new(CType::Named("char".to_string()));
    match ty {
        CType::ConstPtr(inner) if is_byte(inner) => Some(CType::ConstPtr(char_ty())),
        CType::Ptr(inner) if is_byte(inner) => Some(CType::Ptr(char_ty())),
        CType::ConstPtr(inner) => match inner.as_ref() {
            CType::ConstPtr(b) | CType::Ptr(b) if is_byte(b) => {
                Some(CType::ConstPtr(Box::new(char_ptr_for(inner)?)))
            }
            _ => None,
        },
        CType::Ptr(inner) => match inner.as_ref() {
            CType::ConstPtr(b) | CType::Ptr(b) if is_byte(b) => {
                Some(CType::Ptr(Box::new(char_ptr_for(inner)?)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// `bytes("...")` -> `(fc_slice_uint8_t){ .data = (uint8_t*)"...", .len = N }`.
impl Lower {
    /// `bytes("...")`: a slice over a writable static buffer holding the
    /// literal, one per occurrence. The slice may be stored through
    /// (`at(s, i) = v`), which a C string literal must not be; writes
    /// persist, as in any static storage.
    /// The slice of the `embed(...)` constant `e` of type `ty`
    /// (`slice(T)`), its table decoded into a static array (RFC 0026).
    fn embed_slice(&self, e: &ast::EmbedRef, ty: &CType) -> CExpr {
        let elem = match ty {
            CType::Slice(inner) => (**inner).clone(),
            _ => CType::UInt8,
        };
        let scalar = |t: &CType| {
            use crate::embed::Scalar;
            let (bytes, signed) = match t {
                CType::UInt8 => (1, false),
                CType::Int8 => (1, true),
                CType::UInt16 => (2, false),
                CType::Int16 => (2, true),
                CType::UInt32 => (4, false),
                CType::Int32 => (4, true),
                CType::UInt64 => (8, false),
                CType::Int64 => (8, true),
                _ => return None,
            };
            Some(Scalar { bytes, signed })
        };
        let (scalars, record) = match &elem {
            CType::Named(n) => (
                self.struct_fields
                    .get(n)
                    .map(|fields| fields.iter().map(|(_, t)| scalar(t)).collect())
                    .unwrap_or(None)
                    .unwrap_or_default(),
                true,
            ),
            t => (scalar(t).into_iter().collect::<Vec<_>>(), false),
        };
        let size = crate::embed::element_size(&scalars);
        let data: std::sync::Arc<[u8]> = e
            .data
            .as_ref()
            .map(|d| d.bytes.clone())
            .unwrap_or_else(|| std::sync::Arc::from(Vec::new()));
        let count = data.len().checked_div(size).unwrap_or(0);
        let key = (e.name.clone(), Self::c_type_to_name(&elem));
        self.fn_used_table.set(true);
        let mut tables = self.tables.borrow_mut();
        let name = match tables.1.get(&key) {
            Some(n) => n.clone(),
            None => {
                let name = format!("fc_embed_{}", tables.0.len());
                tables.0.push(CTable {
                    name: name.clone(),
                    elem: elem.clone(),
                    scalars,
                    record,
                    data,
                    count,
                });
                tables.1.insert(key, name.clone());
                name
            }
        };
        CExpr::Compound {
            ty: CType::Slice(Box::new(elem)),
            fields: vec![
                ("data".to_string(), CExpr::Ident(name)),
                ("len".to_string(), CExpr::IntLit(count.to_string())),
            ],
        }
    }

    fn bytes_slice(&self, value: &str) -> CExpr {
        let mut buffers = self.byte_buffers.borrow_mut();
        let name = if self.buffer_owner.is_empty() {
            let k = self.global_buffer_count.get();
            self.global_buffer_count.set(k + 1);
            format!("fc_bytes_{}", k)
        } else {
            let k = self.buffer_count.get();
            self.buffer_count.set(k + 1);
            format!("fc_bytes_{}_{}", self.buffer_owner, k)
        };
        buffers.push(CByteBuffer {
            name: name.clone(),
            value: value.to_string(),
        });
        CExpr::Compound {
            ty: CType::Slice(Box::new(CType::UInt8)),
            fields: vec![
                ("data".to_string(), CExpr::Ident(name)),
                ("len".to_string(), CExpr::IntLit(value.len().to_string())),
            ],
        }
    }
}

/// Emitted C struct name for a `slice(T)` / `opt(T)` / `res(T, E)`
/// instantiation (`fc_slice_T`, `fc_opt_T`, `fc_res_T_E`), `None` for
/// every other type. The emitter uses the same naming, so a type and
/// its generated definition always agree.
pub(crate) fn generic_struct_name(ty: &CType) -> Option<String> {
    match ty {
        CType::Slice(inner) => Some(format!("fc_slice_{}", Lower::c_type_to_name(inner))),
        CType::Opt(inner) => Some(format!("fc_opt_{}", Lower::c_type_to_name(inner))),
        CType::Res(ok, err) => Some(format!(
            "fc_res_{}_{}",
            Lower::c_type_to_name(ok),
            Lower::c_type_to_name(err)
        )),
        _ => None,
    }
}

/// Topologically order type definitions so a struct holding another struct
/// as a direct (non-pointer) field is declared after its dependency. Used
/// to fix ordering when struct mono synthesizes `Vec_u8` while the
/// user-defined `Str { data: Vec_u8 }` comes earlier alphabetically.
///
/// Algorithm: scan each struct's field types for direct `Named(...)`
/// references that name another struct in the list. Edge `A -> B` means
/// `A` depends on `B`. Stable sort with dependencies first, breaking ties
/// by name so the output stays deterministic.
fn topo_sort_typedefs(defs: &mut [CDecl]) {
    use std::collections::{HashMap, HashSet};

    fn get_name(decl: &CDecl) -> &str {
        match decl {
            CDecl::Struct { name, .. } => name,
            CDecl::Typedef { name, .. } => name,
            CDecl::Enum { name, .. } => name,
            CDecl::TaggedUnion { name, .. } => name,
        }
    }

    /// Collect every `Named(n)` reachable through direct (non-pointer)
    /// type constructors. Pointers and slices erase to a forward decl
    /// at C-level, so `Foo* bar;` doesn't require `Foo` defined first.
    fn collect_direct_deps(ty: &CType, deps: &mut HashSet<String>) {
        match ty {
            CType::Named(n) => {
                deps.insert(n.clone());
            }
            CType::Array(inner, _) => collect_direct_deps(inner, deps),
            // Slice/Opt/Res lower to named structs stored by value, so the
            // generated struct itself is the dependency (its own fields
            // carry the dependency on the payload types).
            CType::Slice(_) | CType::Opt(_) | CType::Res(_, _) => {
                if let Some(name) = generic_struct_name(ty) {
                    deps.insert(name);
                }
            }
            // Pointers don't need the pointee declared first.
            CType::Ptr(_)
            | CType::ConstPtr(_)
            | CType::FnPtr { .. }
            | CType::Void
            | CType::Bool
            | CType::Int8
            | CType::Int16
            | CType::Int32
            | CType::Int64
            | CType::UInt8
            | CType::UInt16
            | CType::UInt32
            | CType::UInt64
            | CType::Float
            | CType::Double
            | CType::FloatIeee
            | CType::DoubleIeee
            | CType::SizeT
            | CType::PtrDiffT => {}
        }
    }

    let names: HashSet<String> = defs.iter().map(|d| get_name(d).to_string()).collect();
    let mut deps_of: HashMap<String, HashSet<String>> = HashMap::new();
    for decl in defs.iter() {
        let name = get_name(decl).to_string();
        let mut deps = HashSet::new();
        if let CDecl::Struct { fields, .. } = decl {
            for f in fields {
                collect_direct_deps(&f.ty, &mut deps);
            }
        }
        if let CDecl::TaggedUnion {
            tag_type, members, ..
        } = decl
        {
            deps.insert(tag_type.clone());
            for t in members.iter().flat_map(|(_, p)| p) {
                collect_direct_deps(t, &mut deps);
            }
        }
        // Restrict to deps that are actually in `defs`; ignore externs.
        deps.retain(|d| names.contains(d) && d != &name);
        deps_of.insert(name, deps);
    }

    // Kahn's algorithm with deterministic tie-breaking by name.
    let mut sorted: Vec<String> = Vec::with_capacity(defs.len());
    let mut visited: HashSet<String> = HashSet::new();
    let mut all_names: Vec<String> = defs.iter().map(|d| get_name(d).to_string()).collect();
    all_names.sort();
    let mut progress = true;
    while progress {
        progress = false;
        for name in &all_names {
            if visited.contains(name) {
                continue;
            }
            if deps_of[name].iter().all(|d| visited.contains(d)) {
                sorted.push(name.clone());
                visited.insert(name.clone());
                progress = true;
            }
        }
    }
    // Anything left over has a cycle; append in alphabetical order so
    // the emitter still produces deterministic output and the C
    // compiler surfaces the cycle as a definition-order error.
    for name in &all_names {
        if !visited.contains(name) {
            sorted.push(name.clone());
        }
    }

    let order: HashMap<String, usize> = sorted
        .into_iter()
        .enumerate()
        .map(|(i, n)| (n, i))
        .collect();
    defs.sort_by_key(|d| order.get(get_name(d)).copied().unwrap_or(usize::MAX));
}

/// `e.name`, a synthetic field read (RFC 0017's container views).
fn field_of(e: &ast::Expr, name: &str) -> ast::Expr {
    ast::Expr::Field {
        base: Box::new(e.clone()),
        field: name.to_string(),
        span: e.span(),
    }
}
