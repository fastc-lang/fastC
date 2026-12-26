//! Type checking pass
//!
//! This pass:
//! 1. Infers types for all expressions
//! 2. Checks that operators are applied to correct types
//! 3. Checks that function calls have correct arguments
//! 4. Tracks unsafe context and enforces safety rules

mod arrays;
mod context;
mod contracts;
mod escape;
mod floats;
mod intfn;
mod moves;
mod noalias;
mod safety;
mod shorthand;
mod sumtypes;
mod table;
mod views;

pub use context::*;
pub(crate) use contracts::literal_value;
pub use safety::*;
pub(crate) use shorthand::mentions as mentions_any;
pub(crate) use sumtypes::{binder_types, find_variant, has_payload, instantiate, payload_types};
pub use table::{FnTypes, TypeTable};

use crate::ast::{
    BinOp, Block, ConstExpr, EnumDecl, Expr, ExternItem, File, FnDecl, Item, PrimitiveType, Repr,
    Stmt, StructDecl, TraitDecl, TypeExpr, UnaryOp,
};
use crate::diag::CompileError;
use crate::lexer::Span;
use crate::resolve::{Symbol, SymbolKind, SymbolTable};
use std::collections::{HashMap, HashSet};

/// Type checker
pub struct TypeChecker<'a> {
    source: &'a str,
    symbols: SymbolTable,
    safety: SafetyContext,
    current_fn_return_type: Option<TypeExpr>,
    omitted_return_type: bool,
    errors: Vec<CompileError>,
    enum_decls: HashMap<String, EnumDecl>,
    struct_decls: HashMap<String, StructDecl>,
    /// Trait declarations indexed by name. Populated from `Item::Trait`
    /// entries during the first pass; consulted by the method-call
    /// dispatch path when the receiver's type is a bounded type parameter.
    traits: HashMap<String, TraitDecl>,
    /// `(type_name → set of trait names it implements)`. Populated from
    /// `Item::Impl` entries with a `trait_name`. Mono uses this to verify
    /// bound satisfaction; typecheck uses it to confirm calls on
    /// concrete-typed receivers resolve to a real impl.
    trait_impls: HashMap<String, std::collections::HashSet<String>>,
    /// Every expression's type, by function (see [`TypeTable`]).
    types: TypeTable,
    /// Mangled name (`mod__fn`) of the function being checked; types
    /// are recorded only inside a function.
    current_fn: Option<String>,
    /// Source `if` offsets and their typed replacement for the legacy
    /// `unwrap_checked` pattern. Used by the opt-in 2.0 migration.
    pub(crate) unwrap_patterns: HashMap<usize, &'static str>,
    /// Enclosing inline `mod` names, for mangling.
    module_path: Vec<String>,
    /// Refined struct fields, `(struct, field)` -> alias (#22). Writes to
    /// them are flow points, recorded in `refine_flows`.
    refined_fields: HashMap<(String, String), String>,
    /// Field assignments into refined fields found while checking.
    refine_flows: Vec<((String, Span), crate::refine::Flow)>,
    /// Nesting depth of `defer` bodies around the statement being checked.
    defer_depth: usize,
    /// Span of the callee of the call being checked: the one place a
    /// variadic extern's name may appear (#181).
    callee_span: Option<Span>,
    /// Type parameters of the function being checked (escape analysis
    /// treats them as opaque, #207).
    current_generics: HashSet<String>,
    /// Prelude structs whose fields only the prelude may write (#208):
    /// see [`crate::prelude::is_sealed_struct`].
    sealed: HashSet<String>,
    /// Method calls (by function, then call span) whose receiver is
    /// passed by value, so the move check moves it (#217).
    by_value_receivers: HashMap<String, HashSet<(usize, usize)>>,
    /// The type parameters each generic function copies (#217, RFC 0008).
    copies: HashMap<String, std::collections::BTreeMap<String, (Span, String)>>,
    /// Every call to a generic function, with its type arguments.
    generic_calls: Vec<moves::GenericCall>,
    /// Types with an `impl Drop`.
    drop_types: HashSet<String>,
    /// Checking a contract clause: the body shorthand does not apply.
    in_contract: bool,
    /// What the body shorthand of RFC 0010 means here (`let x = e;`, a
    /// literal typed by its context), for [`crate::elaborate`].
    elab: crate::elaborate::Elaborations,
    /// Span of the function being checked. A literal outside it (a
    /// closure's capture, inlined by desugar) keeps its own type.
    fn_span: Span,
    /// A generic call left one of its type parameters unbound.
    unresolved_generic: bool,
    /// Locals of the current function bound by `let x = <literal>;`, for
    /// the hint when one is later used at another type.
    literal_lets: HashSet<String>,
    /// Every `const`, for evaluating array lengths (RFC 0022).
    const_table: crate::consteval::Table,
    /// `embed(...)` constants, by canonical name (RFC 0026): read-only.
    embed_consts: HashSet<String>,
    /// The function being checked may read `untrusted(T)` as `T`: a
    /// `@validator`, or the trusted prelude (RFC 0025).
    may_unwrap: bool,
    /// The function being checked mentions `untrusted` (its escape and
    /// move checks then run on the erased function).
    saw_untrusted: bool,
    /// Every `@validator` of the program, for the hints (RFC 0025).
    validators: Vec<crate::untrusted::ValidatorSig>,
    /// Functions whose return type is a refined alias (#22).
    refined_returns: HashSet<String>,
}

impl<'a> TypeChecker<'a> {
    pub fn new(source: &'a str, symbols: SymbolTable) -> Self {
        Self {
            source,
            symbols,
            safety: SafetyContext::new(),
            current_fn_return_type: None,
            omitted_return_type: false,
            errors: Vec::new(),
            enum_decls: HashMap::new(),
            struct_decls: HashMap::new(),
            traits: HashMap::new(),
            trait_impls: HashMap::new(),
            types: TypeTable::default(),
            current_fn: None,
            unwrap_patterns: HashMap::new(),
            module_path: Vec::new(),
            refined_fields: HashMap::new(),
            refine_flows: Vec::new(),
            defer_depth: 0,
            callee_span: None,
            current_generics: HashSet::new(),
            sealed: HashSet::new(),
            by_value_receivers: HashMap::new(),
            copies: HashMap::new(),
            generic_calls: Vec::new(),
            drop_types: HashSet::new(),
            in_contract: false,
            elab: crate::elaborate::Elaborations::default(),
            fn_span: 0..0,
            unresolved_generic: false,
            literal_lets: HashSet::new(),
            const_table: crate::consteval::Table::default(),
            embed_consts: HashSet::new(),
            may_unwrap: false,
            saw_untrusted: false,
            validators: Vec::new(),
            refined_returns: HashSet::new(),
        }
    }

    /// What the body shorthand of RFC 0010 in the checked program means,
    /// leaving an empty record behind. Empty for a program written in the
    /// long form. See [`crate::elaborate`].
    pub fn take_elaborations(&mut self) -> crate::elaborate::Elaborations {
        std::mem::take(&mut self.elab)
    }

    /// Tell the checker which struct fields have refined types, so it can
    /// record the field assignments that flow into them (#22).
    pub fn set_refinements(&mut self, refinements: &crate::refine::Refinements) {
        self.refined_fields = refinements.fields.clone();
        self.refined_returns = refinements
            .fns
            .iter()
            .filter(|(_, f)| f.ret.is_some())
            .map(|(name, _)| name.clone())
            .collect();
    }

    /// The field-assignment flows found by [`TypeChecker::check`].
    pub fn take_refine_flows(&mut self) -> Vec<((String, Span), crate::refine::Flow)> {
        std::mem::take(&mut self.refine_flows)
    }

    /// The struct a field access `base.field` reads, from the type the
    /// checker recorded for `base`.
    fn field_owner(&self, base: &Expr) -> Option<String> {
        let f = self.current_fn.as_ref()?;
        let ty = self.types.function(f)?.get(base)?;
        let ty = match ty {
            TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => inner.as_ref(),
            other => other,
        };
        match ty {
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => Some(n.clone()),
            _ => None,
        }
    }

    /// The refined alias of the field `lhs` names, if `lhs` is a field
    /// access to a refined field. An access whose struct can't be
    /// determined, to a field name some struct refines, is an error: the
    /// write could not be checked.
    fn refined_field_of(&mut self, lhs: &Expr) -> Option<String> {
        let Expr::Field { base, field, span } = lhs else {
            return None;
        };
        if !self.refined_fields.keys().any(|(_, f)| f == field) {
            return None;
        }
        match self.field_owner(base) {
            Some(s) => self.refined_fields.get(&(s, field.clone())).cloned(),
            None => {
                self.error_with_hint(
                    format!(
                        "can't tell which struct's field `{}` this is, and a struct has a \
                         refined field of that name",
                        field
                    ),
                    span.clone(),
                    "bind the struct to a typed local first",
                );
                None
            }
        }
    }

    /// `lhs = rhs` where `lhs` may be a refined field: record the flow.
    fn record_field_flow(&mut self, lhs: &Expr, rhs: &Expr) {
        if let Some(alias) = self.refined_field_of(lhs)
            && let Some(f) = self.current_fn.clone()
        {
            self.refine_flows.push((
                (f, rhs.span()),
                crate::refine::Flow {
                    refinement: alias,
                    kind: crate::refine::FlowKind::Field,
                    in_defer: self.defer_depth > 0,
                },
            ));
        }
    }

    /// The expression types recorded by [`TypeChecker::check`], leaving an
    /// empty table behind. Verification reads it; lowering still infers
    /// its own C types.
    pub fn take_types(&mut self) -> TypeTable {
        let data_enums = self
            .enum_decls
            .iter()
            .filter(|(_, d)| has_payload(d))
            .map(|(n, _)| n.clone())
            .collect();
        let mut types = std::mem::take(&mut self.types);
        types.set_data_enums(data_enums);
        types.set_rawm_types(self.rawm_types());
        types
    }

    /// The program's own structs and enums that hold a `rawm` pointer in a
    /// field or a payload, directly or through another of them (RFC 0017:
    /// such a value can carry a pointer into a vector's buffer to a callee
    /// that writes through it). The prelude's are left out: those with a
    /// `rawm` field are sealed (only the prelude builds one) and own the
    /// memory it points to.
    fn rawm_types(&self) -> HashSet<String> {
        fn holds(t: &TypeExpr, set: &HashSet<String>) -> bool {
            match t {
                TypeExpr::Rawm(_) => true,
                TypeExpr::Named(n) => set.contains(n),
                TypeExpr::NamedGeneric(n, args) => {
                    set.contains(n) || args.iter().any(|a| holds(a, set))
                }
                TypeExpr::Ref(t)
                | TypeExpr::Mref(t)
                | TypeExpr::Raw(t)
                | TypeExpr::Own(t)
                | TypeExpr::Slice(t)
                | TypeExpr::Opt(t)
                | TypeExpr::Untrusted(t)
                | TypeExpr::Arr(t, _) => holds(t, set),
                TypeExpr::Res(a, b) => holds(a, set) || holds(b, set),
                TypeExpr::Fn { params, ret, .. } => {
                    params.iter().any(|p| holds(p, set)) || holds(ret, set)
                }
                TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
            }
        }
        let user = |span: &Span| span.start < crate::diag::files::PRELUDE_BASE;
        let mut members: Vec<(&String, Vec<&TypeExpr>)> = Vec::new();
        for (n, d) in &self.struct_decls {
            if user(&d.span) {
                members.push((n, d.fields.iter().map(|f| &f.ty).collect()));
            }
        }
        for (n, d) in &self.enum_decls {
            if user(&d.span) {
                let payloads = d.variants.iter().flat_map(|v| v.fields.iter().flatten());
                members.push((n, payloads.collect()));
            }
        }
        let mut set = HashSet::new();
        loop {
            let before = set.len();
            for (n, tys) in &members {
                if !set.contains(*n) && tys.iter().any(|t| holds(t, &set)) {
                    set.insert((*n).clone());
                }
            }
            if set.len() == before {
                return set;
            }
        }
    }

    pub fn check(&mut self, file: &File) -> Result<(), CompileError> {
        // First pass: collect type declarations for validation (including from modules)
        self.collect_type_decls(&file.items, &mut Vec::new());
        // A generic enum that recurses with new type arguments has no
        // finite set of instantiations: every analysis below that walks
        // payload types (ownership, references, views) would not end.
        self.check_generic_recursion();
        if !self.errors.is_empty() {
            return Err(CompileError::multiple(std::mem::take(&mut self.errors)));
        }
        self.const_table = crate::consteval::Table::new(&file.items);
        self.validators =
            crate::untrusted::validators(&file.items, crate::diag::files::PRELUDE_BASE);

        // Second pass: type check items
        for item in &file.items {
            self.check_item(item);
        }

        // A generic function that copies its `T` may not be called with
        // an owning `T` (#217, RFC 0008).
        if std::env::var_os("FASTC_DEBUG_COPIES").is_some() {
            let mut keys: Vec<_> = self.copies.iter().collect();
            keys.sort_by(|a, b| a.0.cmp(b.0));
            for (f, m) in keys {
                for (p, (sp, how)) in m {
                    eprintln!("COPIES {f} {p} @{}: {how}", sp.start);
                }
            }
        }
        // With shorthand to elaborate, the checker runs again on the long
        // form, and that run does this check.
        if self.errors.is_empty() && self.elab.is_empty() {
            let info = moves::OwnInfo {
                structs: &self.struct_decls,
                drops: &self.drop_types,
                enums: &self.enum_decls,
            };
            let found = moves::check_generic_calls(
                &mut self.copies,
                &self.generic_calls,
                &info,
                self.source,
            );
            self.errors.extend(found);
        }

        // Return all errors collected during type checking
        if !self.errors.is_empty() {
            Err(CompileError::multiple(std::mem::take(&mut self.errors)))
        } else {
            Ok(())
        }
    }

    /// Recursively collect enum/struct/trait declarations and trait-impl
    /// table entries from items (including modules).
    ///
    /// Types are keyed by the name the qualified AST refers to them by
    /// (issue #124): the bare name at the root, the `::` path for a
    /// module's type (`m::S`), so a root `struct S` and `mod m { struct S }`
    /// don't collide. Generic structs too (#132).
    fn collect_type_decls(&mut self, items: &[Item], path: &mut Vec<String>) {
        let qualified = |path: &[String], name: &str| {
            if path.is_empty() {
                name.to_string()
            } else {
                format!("{}::{}", path.join("::"), name)
            }
        };
        for item in items {
            match item {
                Item::Enum(enum_decl) => {
                    self.enum_decls
                        .insert(qualified(path, &enum_decl.name), enum_decl.clone());
                }
                Item::Struct(struct_decl) => {
                    let name = qualified(path, &struct_decl.name);
                    if crate::prelude::is_sealed_struct(&name, struct_decl) {
                        self.sealed.insert(name.clone());
                    }
                    self.struct_decls.insert(name, struct_decl.clone());
                }
                Item::Trait(trait_decl) => {
                    self.traits
                        .insert(trait_decl.name.clone(), trait_decl.clone());
                }
                Item::Const(c) if matches!(c.value, ConstExpr::Embed(_)) => {
                    self.embed_consts.insert(qualified(path, &c.name));
                }
                Item::Impl(impl_block) => {
                    if let Some(trait_name) = &impl_block.trait_name {
                        if trait_name == "Drop" {
                            self.drop_types.insert(qualified(path, &impl_block.target));
                        }
                        self.trait_impls
                            .entry(qualified(path, &impl_block.target))
                            .or_default()
                            .insert(trait_name.clone());
                    }
                }
                Item::Mod(mod_decl) => {
                    if let Some(body) = &mod_decl.body {
                        path.push(mod_decl.name.clone());
                        self.collect_type_decls(body, path);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }

    fn check_item(&mut self, item: &Item) {
        match item {
            Item::Fn(fn_decl) => self.check_fn(fn_decl),
            Item::Struct(struct_decl) => {
                // Its type parameters are in scope in its fields.
                let prev = std::mem::replace(
                    &mut self.current_generics,
                    struct_decl
                        .generics
                        .iter()
                        .map(|g| g.name.clone())
                        .collect(),
                );
                for field in &struct_decl.fields {
                    self.reject_void_value(&field.ty, "struct field", &field.span);
                    self.reject_array_types(&field.ty, &field.span);
                }
                let name = if self.module_path.is_empty() {
                    struct_decl.name.clone()
                } else {
                    format!("{}::{}", self.module_path.join("::"), struct_decl.name)
                };
                self.check_struct_cycle(struct_decl, &name);
                self.current_generics = prev;
            }
            Item::Enum(enum_decl) => {
                let name = if self.module_path.is_empty() {
                    enum_decl.name.clone()
                } else {
                    format!("{}::{}", self.module_path.join("::"), enum_decl.name)
                };
                self.check_enum(enum_decl, &name, false);
            }
            Item::Const(const_decl) => self.check_const(const_decl),
            Item::Opaque(_) => {}
            Item::Extern(extern_block) => {
                // Validate FFI types in extern signatures
                for extern_item in &extern_block.items {
                    if let ExternItem::Enum(enum_decl) = extern_item {
                        self.check_enum(enum_decl, &enum_decl.name, true);
                    }
                    if let ExternItem::Fn(proto) = extern_item {
                        // Check return type
                        self.validate_ffi_type(&proto.return_type, &proto.span);
                        self.reject_array_return(&proto.return_type, &proto.span);
                        // Check parameters
                        for param in &proto.params {
                            self.validate_ffi_type(&param.ty, &proto.span);
                            self.reject_array_types(&param.ty, &proto.span);
                        }
                    }
                }
            }
            Item::Use(_) => {} // Module imports resolved during name resolution
            Item::Mod(mod_decl) => self.check_mod(mod_decl),
            Item::Impl(_) | Item::Trait(_) => {} // Desugared away before typecheck.
            Item::TypeAlias(alias) => self.check_type_alias(alias),
        }
    }

    /// A refinement predicate is typed like a contract clause, with `self`
    /// of the (expanded) base type. Its types are recorded under
    /// `type#<alias>` so VIR can lower it.
    fn check_type_alias(&mut self, alias: &crate::ast::TypeAliasDecl) {
        let Some(pred) = &alias.refinement else {
            return;
        };
        let qualified = crate::refine::display(&self.module_path, &alias.name);
        let prev = self
            .current_fn
            .replace(crate::refine::pred_table_key(&qualified));
        self.symbols.enter_scope();
        let _ = self.symbols.define(Symbol {
            name: "self".to_string(),
            kind: SymbolKind::Variable,
            ty: alias.ty.clone(),
            span: alias.span.clone(),
        });
        self.check_contract(pred, contracts::Clause::Refinement);
        self.symbols.exit_scope();
        self.current_fn = prev;
    }

    /// Verify a method-call invocation against the method's function type.
    /// Returns the method's return type. Reports diagnostics for arity,
    /// receiver-compatibility, and argument-type mismatches.
    fn check_method_call(
        &mut self,
        field: &str,
        method_ty: &TypeExpr,
        recv_ty: &TypeExpr,
        base: &Expr,
        args: &[Expr],
        span: &Span,
    ) -> TypeExpr {
        if let TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } = method_ty
        {
            if *is_unsafe && !self.safety.is_unsafe() {
                self.error_with_hint(
                    "call to unsafe method requires unsafe block".to_string(),
                    span.clone(),
                    "wrap the call in an unsafe block: unsafe { ... }",
                );
            }
            if args.len() + 1 != params.len() {
                self.error(
                    format!(
                        "method '{}' expected {} argument(s) (after receiver), got {}",
                        field,
                        params.len().saturating_sub(1),
                        args.len()
                    ),
                    span.clone(),
                );
                return (**ret).clone();
            }
            let self_formal = &params[0];
            // A method of `T` reads its receiver as a `T` (`x.eq(...)`
            // would compare untrusted data), unless it takes
            // `untrusted(...)` (RFC 0025).
            if !crate::untrusted::contains(self_formal)
                && self.reject_untrusted(
                    recv_ty,
                    base,
                    &format!("the receiver of `.{}(...)`", field),
                )
            {
                return (**ret).clone();
            }
            if !matches!(self_formal, TypeExpr::Ref(_) | TypeExpr::Mref(_))
                && let Some(f) = self.current_fn.clone()
            {
                self.by_value_receivers
                    .entry(f)
                    .or_default()
                    .insert((span.start, span.end));
            }
            // Auto-address value receivers; pass references through.
            let recv_compat = self
                .types_compatible(self_formal, &TypeExpr::Ref(Box::new(recv_ty.clone())))
                || self.types_compatible(self_formal, recv_ty);
            if !recv_compat {
                self.error_type_mismatch(self_formal, recv_ty, &base.span());
            }
            for (arg, param_ty) in args.iter().zip(params.iter().skip(1)) {
                let arg_ty = self.infer_expected(arg, param_ty);
                if !self.types_compatible(param_ty, &arg_ty) {
                    self.error_type_mismatch(param_ty, &arg_ty, &arg.span());
                }
            }
            return (**ret).clone();
        }
        // Method symbol exists but its type isn't a function — programmer
        // error somewhere upstream. Report and continue.
        self.error(
            format!("'{}' is not callable as a method", field),
            span.clone(),
        );
        TypeExpr::Void
    }

    fn check_fn(&mut self, fn_decl: &FnDecl) {
        // A function whose body a per-module check elided was checked when
        // its module last checked cleanly, against the same declarations
        // (RFC 0015, [`crate::db::units`]). A proof still checks its
        // contracts, whose types verification reads; a check skips it.
        let elided = crate::db::units::elided_contracts(fn_decl.span.start);
        if elided == Some(false) {
            return;
        }
        let elided = elided.is_some();
        // Enter function scope
        self.symbols.enter_scope();

        // Track if this is an unsafe function
        if fn_decl.is_unsafe {
            self.safety.enter_unsafe();
        }

        // `main` returns the process exit status. Since `-> void` may be
        // left out (RFC 0010), `fn main() { .. }` is easy to write by
        // accident; it never produced valid C.
        if fn_decl.name == "main"
            && self.module_path.is_empty()
            && !fn_decl.is_test
            && fn_decl.return_type != TypeExpr::Primitive(PrimitiveType::I32)
        {
            self.error_with_hint(
                format!("`fn main` must return `i32`, not `{}`", fn_decl.return_type),
                fn_decl.span.clone(),
                "main returns the exit status: `fn main() -> i32 { ...; return 0; }`",
            );
        }
        let prev_generics = std::mem::replace(
            &mut self.current_generics,
            fn_decl.generics.iter().map(|g| g.name.clone()).collect(),
        );
        // The return type, with the type parameters in scope (a parameter
        // named like a struct is not that struct).
        self.reject_array_return(&fn_decl.return_type, &fn_decl.span);
        self.current_fn_return_type = Some(fn_decl.return_type.clone());
        self.omitted_return_type = fn_decl.name != "main"
            && matches!(fn_decl.return_type, TypeExpr::Void)
            && self
                .source
                .get(fn_decl.span.start..fn_decl.body.span.start)
                .is_some_and(|header| header.trim_end().ends_with(')'));
        let prev_span = std::mem::replace(&mut self.fn_span, fn_decl.span.clone());
        let prev_literal_lets = std::mem::take(&mut self.literal_lets);
        let prev_fn = self.current_fn.replace(if self.module_path.is_empty() {
            fn_decl.name.clone()
        } else {
            format!("{}__{}", self.module_path.join("__"), fn_decl.name)
        });

        // Define type parameters in scope so the method-dispatch path can
        // recover their bounds (`T: Trait`) at call sites inside the body.
        for tp in &fn_decl.generics {
            let symbol = Symbol {
                name: tp.name.clone(),
                kind: SymbolKind::TypeParam {
                    bounds: tp.bounds.clone(),
                },
                ty: TypeExpr::Named(tp.name.clone()),
                span: tp.span.clone(),
            };
            let _ = self.symbols.define(symbol);
        }

        // RFC 0025: a validator (and the trusted prelude) reads its
        // untrusted input as the plain type.
        let prev_unwrap = std::mem::replace(
            &mut self.may_unwrap,
            crate::untrusted::is_validator(fn_decl)
                || fn_decl.span.start >= crate::diag::files::PRELUDE_BASE,
        );
        let prev_saw = std::mem::replace(
            &mut self.saw_untrusted,
            fn_decl
                .params
                .iter()
                .any(|p| crate::untrusted::contains(&p.ty))
                || crate::untrusted::contains(&fn_decl.return_type),
        );
        if crate::untrusted::is_validator(fn_decl) {
            self.check_validator_signature(fn_decl);
        }

        // Define parameters in scope
        for param in &fn_decl.params {
            self.reject_void_value(&param.ty, "parameter", &param.span);
            self.reject_array_types(&param.ty, &param.span);
            let symbol = Symbol {
                name: param.name.clone(),
                kind: SymbolKind::Variable,
                ty: if self.may_unwrap {
                    crate::untrusted::erase(&param.ty)
                } else {
                    param.ty.clone()
                },
                span: param.span.clone(),
            };
            let _ = self.symbols.define(symbol);
        }

        // Contracts see the parameters; `@ensures` also sees `result`.
        for clause in &fn_decl.requires {
            self.check_contract(clause, contracts::Clause::Requires);
        }
        // So does a function's `@decreases` measure (#294).
        for clause in fn_decl.decreases.iter().flat_map(|d| d.exprs.iter()) {
            self.check_measure(clause);
        }

        // Check body, unless elided (above).
        let errors_before = self.errors.len();
        let elab_before = self.elab.len();
        if !elided {
            // A predicate's expression is a clause (RFC 0023). A pure
            // function (a predicate is one) is never elided: specifications
            // inline its body (`crate::db::units`).
            if let Some(value) = fn_decl.pred_body() {
                self.check_contract(value, contracts::Clause::Pred);
            } else {
                self.check_block(&fn_decl.body);
            }
        }

        // References to locals must not outlive them (#207, RFC 0007).
        // Skipped when the body already has type errors: its types are
        // unreliable, and the program is rejected anyway.
        // A body with shorthand is checked again in the long form, where
        // these run.
        if !elided
            && self.errors.len() == errors_before
            && self.elab.len() == elab_before
            && let Some(name) = self.current_fn.clone()
        {
            // These see the program after `untrusted` is erased (RFC 0025).
            let erased;
            let fn_decl = if self.saw_untrusted {
                let mut f = fn_decl.clone();
                crate::untrusted::erase_fn(&mut f);
                erased = f;
                &erased
            } else {
                fn_decl
            };
            let info = escape::TypeInfo {
                structs: &self.struct_decls,
                enums: &self.enum_decls,
                params: self.current_generics.clone(),
            };
            let found = escape::check_fn(fn_decl, self.types.function(&name), &info, self.source);
            let escaped = !found.is_empty();
            self.errors.extend(found);
            // Slice views of vectors are passed straight to a call (RFC 0017).
            let found = views::check_fn(
                fn_decl,
                self.types.function(&name),
                &views::Decls {
                    structs: &self.struct_decls,
                    enums: &self.enum_decls,
                },
                self.source,
            );
            self.errors.extend(found);

            // An `mref` is exclusive (#286, RFC 0016). After an escape
            // error the provenance it relies on is already wrong.
            if !escaped {
                let found =
                    noalias::check_fn(fn_decl, self.types.function(&name), &info, self.source);
                self.errors.extend(found);
            }

            // A value that owns heap memory has one owner (#217, RFC 0008).
            let info = moves::OwnInfo {
                structs: &self.struct_decls,
                drops: &self.drop_types,
                enums: &self.enum_decls,
            };
            let empty = HashSet::new();
            let receivers = self.by_value_receivers.get(&name).unwrap_or(&empty);
            let found = moves::check_fn(
                fn_decl,
                &name,
                self.types.function(&name),
                &info,
                self.current_generics.clone(),
                receivers,
                self.source,
            );
            self.errors.extend(found.errors);
            if !found.copies.is_empty() {
                self.copies.insert(name.clone(), found.copies);
            }
        }

        if !fn_decl.ensures.is_empty() {
            self.symbols.enter_scope();
            if !matches!(fn_decl.return_type, TypeExpr::Void) {
                let _ = self.symbols.define(Symbol {
                    name: "result".to_string(),
                    kind: SymbolKind::Variable,
                    ty: fn_decl.return_type.clone(),
                    span: fn_decl.span.clone(),
                });
            }
            for clause in &fn_decl.ensures {
                self.check_contract(clause, contracts::Clause::Ensures);
            }
            self.symbols.exit_scope();
        }

        // Reset state
        self.may_unwrap = prev_unwrap;
        self.saw_untrusted = prev_saw;
        self.current_generics = prev_generics;
        self.fn_span = prev_span;
        self.literal_lets = prev_literal_lets;
        self.current_fn = prev_fn;
        self.current_fn_return_type = None;
        if fn_decl.is_unsafe {
            self.safety.exit_unsafe();
        }
        self.symbols.exit_scope();
    }

    fn check_mod(&mut self, mod_decl: &crate::ast::ModDecl) {
        if let Some(body) = &mod_decl.body {
            // Look up the module's scope_id from the symbol table
            if let Some(sym) = self.symbols.lookup(&mod_decl.name)
                && let SymbolKind::Module { scope_id } = sym.kind
            {
                let old = self.symbols.set_scope(scope_id);
                self.module_path.push(mod_decl.name.clone());
                for item in body {
                    self.check_item(item);
                }
                self.module_path.pop();
                self.symbols.set_scope(old);
            }
        }
    }

    fn check_block(&mut self, block: &Block) {
        self.symbols.enter_scope();
        for stmt in &block.stmts {
            self.check_stmt(stmt);
        }
        self.symbols.exit_scope();
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => {
                self.saw_untrusted |= crate::untrusted::contains(ty);
                let ty = if *ty == TypeExpr::Infer {
                    self.infer_let_type(name, init, span)
                } else {
                    self.reject_void_value(ty, "variable", span);
                    self.reject_array_types(ty, span);
                    let init_ty = self.infer_expected(init, ty);
                    if !self.types_compatible(ty, &init_ty) {
                        self.error_type_mismatch(ty, &init_ty, span);
                    }
                    ty.clone()
                };

                // Define variable
                let symbol = Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    ty,
                    span: span.clone(),
                };
                let _ = self.symbols.define(symbol);
            }

            Stmt::Assign { lhs, rhs, span } => {
                let lhs_ty = self.infer_expr(lhs);
                let rhs_ty = self.infer_expected(rhs, &lhs_ty);

                if !self.types_compatible(&lhs_ty, &rhs_ty) {
                    self.error_type_mismatch(&lhs_ty, &rhs_ty, span);
                }

                // Check that lhs is assignable
                self.check_assignable(lhs, span);
                self.record_field_flow(lhs, rhs);
            }

            Stmt::Assert { cond, .. } => {
                self.check_contract(cond, contracts::Clause::Assert);
            }

            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => {
                self.reject_array_types(ty, span);
                let init_ty = self.infer_expected(init, ty);
                if !self.types_compatible(ty, &init_ty) {
                    self.error_type_mismatch(ty, &init_ty, span);
                }
                let _ = self.symbols.define(Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    ty: ty.clone(),
                    span: span.clone(),
                });
            }

            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => {
                let cond_ty = self.infer_expr(cond);
                if !self.reject_untrusted(&cond_ty, cond, "a condition") && !self.is_bool(&cond_ty)
                {
                    self.error(
                        format!("condition must be bool, got `{}`", cond_ty),
                        span.clone(),
                    );
                }

                self.check_block(then_block);

                if let Some(else_branch) = else_block {
                    match else_branch {
                        crate::ast::ElseBranch::ElseIf(if_stmt) => self.check_stmt(if_stmt),
                        crate::ast::ElseBranch::Else(block) => self.check_block(block),
                    }
                }
            }

            Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span,
            } => {
                let expr_ty = self.infer_expr(expr);
                // Which branch runs is a decision on the value.
                let expr_ty = if self.reject_untrusted(&expr_ty, expr, "the value of an `if let`") {
                    crate::untrusted::erase(&expr_ty)
                } else {
                    expr_ty
                };
                let (then_ty, else_ty) = self.if_let_types(*pattern, &expr_ty, &expr.span());
                if matches!(pattern, crate::ast::LetPattern::UnwrapChecked)
                    && span.end <= self.source.len()
                {
                    match &expr_ty {
                        TypeExpr::Opt(_) => {
                            self.unwrap_patterns.insert(span.start, "some");
                        }
                        TypeExpr::Res(..) => {
                            self.unwrap_patterns.insert(span.start, "ok");
                        }
                        _ => {}
                    }
                }
                // `if let err(e) = ok(1)`: the side being bound was never
                // given a type (#137).
                if matches!(expr_ty, TypeExpr::Opt(_) | TypeExpr::Res(..)) {
                    let unknown = matches!(then_ty, TypeExpr::Void)
                        || (else_name.is_some() && matches!(else_ty, TypeExpr::Void));
                    if unknown {
                        self.error_with_hint(
                            format!(
                                "the value this `if let` binds has no known type: `{}`",
                                expr_ty
                            ),
                            expr.span(),
                            "give the value a full type first, e.g. `let r: res(i32, E) = ...;`",
                        );
                    }
                }

                // Each branch sees its own binding.
                let branches = [
                    (Some(name), then_ty, Some(then_block)),
                    (else_name.as_ref(), else_ty, else_block.as_ref()),
                ];
                for (bound, ty, block) in branches {
                    let Some(block) = block else { continue };
                    self.symbols.enter_scope();
                    if let Some(bound) = bound {
                        let _ = self.symbols.define(Symbol {
                            name: bound.clone(),
                            kind: SymbolKind::Variable,
                            ty,
                            span: span.clone(),
                        });
                    }
                    for stmt in &block.stmts {
                        self.check_stmt(stmt);
                    }
                    self.symbols.exit_scope();
                }
            }

            Stmt::Match {
                scrutinee,
                arms,
                if_let,
                span,
            } => self.check_match(scrutinee, arms, *if_let, span),

            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => {
                let cond_ty = self.infer_expr(cond);
                if !self.reject_untrusted(&cond_ty, cond, "a condition") && !self.is_bool(&cond_ty)
                {
                    self.error(
                        format!("condition must be bool, got `{}`", cond_ty),
                        span.clone(),
                    );
                }
                for inv in invariants {
                    self.check_contract(inv, contracts::Clause::Invariant);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.check_measure(inv);
                }
                self.check_block(body);
            }

            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.symbols.enter_scope();

                if let Some(init) = init {
                    match init {
                        crate::ast::ForInit::Let { name, ty, init } => {
                            self.saw_untrusted |= crate::untrusted::contains(ty);
                            let ty = if *ty == TypeExpr::Infer {
                                self.infer_let_type(name, init, &init.span())
                            } else {
                                let init_ty = self.infer_expected(init, ty);
                                if !self.types_compatible(ty, &init_ty) {
                                    self.error_type_mismatch(ty, &init_ty, &init.span());
                                }
                                ty.clone()
                            };
                            let symbol = Symbol {
                                name: name.clone(),
                                kind: SymbolKind::Variable,
                                ty,
                                span: 0..0,
                            };
                            let _ = self.symbols.define(symbol);
                        }
                        crate::ast::ForInit::Assign { lhs, rhs } => {
                            let lhs_ty = self.infer_expr(lhs);
                            let rhs_ty = self.infer_expected(rhs, &lhs_ty);
                            if !self.types_compatible(&lhs_ty, &rhs_ty) {
                                self.error_type_mismatch(&lhs_ty, &rhs_ty, &lhs.span());
                            }
                            // Like a statement assignment: read-only places
                            // (a slice's length, a sealed field, a write
                            // through a `ref`) stay read-only here (#208).
                            self.check_assignable(lhs, &lhs.span());
                            self.record_field_flow(lhs, rhs);
                        }
                        crate::ast::ForInit::Call(expr) => {
                            self.infer_expr(expr);
                        }
                    }
                }

                if let Some(cond) = cond {
                    let cond_ty = self.infer_expr(cond);
                    if !self.reject_untrusted(&cond_ty, cond, "a loop condition")
                        && !self.is_bool(&cond_ty)
                    {
                        self.error(
                            format!("for condition must be bool, got `{}`", cond_ty),
                            cond.span(),
                        );
                    }
                }

                if let Some(step) = step {
                    match step {
                        crate::ast::ForStep::Assign { lhs, rhs } => {
                            let lhs_ty = self.infer_expr(lhs);
                            let rhs_ty = self.infer_expected(rhs, &lhs_ty);
                            if !self.types_compatible(&lhs_ty, &rhs_ty) {
                                self.error_type_mismatch(&lhs_ty, &rhs_ty, &lhs.span());
                            }
                            // Like a statement assignment: read-only places
                            // (a slice's length, a sealed field, a write
                            // through a `ref`) stay read-only here (#208).
                            self.check_assignable(lhs, &lhs.span());
                            self.record_field_flow(lhs, rhs);
                        }
                        crate::ast::ForStep::Call(expr) => {
                            self.infer_expr(expr);
                        }
                    }
                }

                for inv in invariants {
                    self.check_contract(inv, contracts::Clause::Invariant);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.check_measure(inv);
                }

                for stmt in &body.stmts {
                    self.check_stmt(stmt);
                }

                self.symbols.exit_scope();
            }

            Stmt::Switch {
                expr,
                cases,
                default,
                span,
            } => {
                let expr_ty = self.infer_expr(expr);

                // Switch must be on integer or enum type
                if self.reject_untrusted(&expr_ty, expr, "a `switch` value") {
                    // Reported: switching on peer data.
                } else if self.is_data_enum(&expr_ty) {
                    self.error_with_hint(
                        format!(
                            "`switch` can't inspect `{}`: its variants carry data",
                            expr_ty
                        ),
                        expr.span(),
                        "use `match e { E_V(x) => { ... } ... }`",
                    );
                } else if !self.is_integer(&expr_ty) && !matches!(expr_ty, TypeExpr::Named(_)) {
                    self.error(
                        format!(
                            "switch expression must be integer or enum, got `{}`",
                            expr_ty
                        ),
                        expr.span(),
                    );
                }

                // Exhaustiveness check for enums
                if let TypeExpr::Named(enum_name) = &expr_ty
                    && let Some(enum_decl) = self.enum_decls.get(enum_name).cloned()
                {
                    let expected_variants: HashSet<String> = enum_decl
                        .variants
                        .iter()
                        .map(|v| format!("{}_{}", enum_name, v.name))
                        .collect();

                    let mut covered_variants = HashSet::new();

                    for case in cases {
                        // Extract variant name from case value
                        if let ConstExpr::Ident(name) = &case.value {
                            covered_variants.insert(name.clone());
                        }
                    }

                    let missing: Vec<_> = expected_variants
                        .difference(&covered_variants)
                        .cloned()
                        .collect();

                    if !missing.is_empty() && default.is_none() {
                        self.error(
                            format!(
                                "non-exhaustive switch on enum '{}': missing variants {:?}",
                                enum_name, missing
                            ),
                            span.clone(),
                        );
                    }
                }

                for case in cases {
                    for stmt in &case.stmts {
                        self.check_stmt(stmt);
                    }
                }

                // Check default block if present
                if let Some(default_stmts) = default {
                    for stmt in default_stmts {
                        self.check_stmt(stmt);
                    }
                }
            }

            Stmt::Return { value, span, tail } => {
                if *tail {
                    self.check_become(value.as_ref(), span);
                }
                let expected = self
                    .current_fn_return_type
                    .clone()
                    .unwrap_or(TypeExpr::Void);

                if let Some(value) = value {
                    let actual = self.infer_expected(value, &expected);
                    if self.omitted_return_type && !self.types_compatible(&expected, &actual) {
                        self.error_with_hint(
                            format!("type mismatch: expected `void`, got `{actual}`"),
                            span.clone(),
                            format!("add `-> {actual}` to the function signature"),
                        );
                    } else if !self.types_compatible(&expected, &actual) {
                        self.error_type_mismatch(&expected, &actual, span);
                    }
                } else if !matches!(expected, TypeExpr::Void) {
                    self.error(
                        format!("expected return value of type `{}`", expected),
                        span.clone(),
                    );
                }
            }

            Stmt::Break { .. } | Stmt::Continue { .. } => {}

            Stmt::Defer { body, .. } => {
                self.defer_depth += 1;
                self.check_block(body);
                self.defer_depth -= 1;
            }

            Stmt::Expr { expr, .. } => {
                self.infer_expr(expr);
            }

            Stmt::Discard { expr, .. } => {
                self.infer_expr(expr);
            }

            Stmt::Unsafe { body, .. } => {
                self.safety.enter_unsafe();
                self.check_block(body);
                self.safety.exit_unsafe();
            }

            Stmt::Block(block) => {
                self.check_block(block);
            }
        }
    }

    /// Infer `expr`'s type and record it in the side table.
    fn infer_expr(&mut self, expr: &Expr) -> TypeExpr {
        let mut ty = self.infer_expr_untracked(expr);
        // A validator reads its untrusted input as the plain type
        // (RFC 0025).
        if self.may_unwrap {
            ty = crate::untrusted::erase(&ty);
        }
        self.record_type(expr, &ty);
        ty
    }

    /// [`Self::infer_expr`] where the context fixes the type (a `let`
    /// annotation, an assignment's target, the return type, a parameter):
    /// `ok(x)` / `err(e)` take the other side of their `res` from it, so
    /// `return ok(x);` in a function returning `res(T, E)` is a `res(T, E)`
    /// (#137). Anything else is inferred as usual.
    fn infer_expected(&mut self, expr: &Expr, expected: &TypeExpr) -> TypeExpr {
        let ty = match (expr, expected) {
            (Expr::Ok { value, .. }, TypeExpr::Res(t, e)) => {
                let t = self.infer_expected(value, t);
                TypeExpr::Res(Box::new(t), e.clone())
            }
            (Expr::Err { value, .. }, TypeExpr::Res(t, e)) => {
                let e = self.infer_expected(value, e);
                TypeExpr::Res(t.clone(), Box::new(e))
            }
            (Expr::Some { value, .. }, TypeExpr::Opt(t)) => {
                let t = self.infer_expected(value, t);
                TypeExpr::Opt(Box::new(t))
            }
            (Expr::Paren { inner, .. }, _) => self.infer_expected(inner, expected),
            // A value passed as untrusted is typed as its payload would be
            // (`f(5)` for an `untrusted(u32)` parameter), then widened.
            (_, TypeExpr::Untrusted(inner)) => return self.infer_expected(expr, inner),
            (Expr::StructLit { name, fields, span }, TypeExpr::NamedGeneric(..)) => {
                self.infer_struct_lit(name, fields, span, Some(expected))
            }
            // A generic enum's variant takes its type arguments from the
            // context (RFC 0011): `let o: Opt2[i64] = Opt2_Some2(5);`,
            // `return Opt2_None2;`.
            (Expr::Call { callee, args, span }, TypeExpr::NamedGeneric(..))
                if matches!(callee.as_ref(), Expr::Ident { name, .. }
                    if self.generic_variant(name).is_some()) =>
            {
                let Expr::Ident { name, .. } = callee.as_ref() else {
                    unreachable!("matched above")
                };
                self.check_constructor(name, callee, args, span, Some(expected))
                    .unwrap_or(TypeExpr::Void)
            }
            (Expr::Ident { name, span }, TypeExpr::NamedGeneric(..))
                if self.generic_variant(name).is_some() =>
            {
                self.check_generic_unit_variant(name, span, expected)
                    .unwrap_or(TypeExpr::Void)
            }
            // An array literal takes its element type and length from the
            // context (RFC 0022).
            (Expr::ArrayLit { elems, count, span }, TypeExpr::Arr(..)) => {
                self.infer_array_lit(elems, count.as_deref(), span, Some(expected))
            }
            // A literal takes its type from the context (RFC 0010, C2).
            (_, TypeExpr::Primitive(p))
                if !self.in_contract && crate::elaborate::is_literal(expr) =>
            {
                return self.type_literal(expr, *p);
            }
            // The operands of `a + 1`, `-x`, ...: a literal among them
            // takes the context's type when nothing else fixes it.
            (Expr::Binary { .. } | Expr::Unary { .. }, TypeExpr::Primitive(_))
                if !self.in_contract =>
            {
                self.infer_hinted(expr, Some(expected))
            }
            _ => return self.infer_expr(expr),
        };
        self.record_type(expr, &ty);
        ty
    }

    /// The type of the struct literal `name { fields }`, checking each
    /// field value against its declared type. A generic struct's type
    /// arguments come from `expected` (the type the context fixes) when
    /// it names the same struct, so a field value can be typed from it
    /// (`Box { w: ok(x) }` as a `Box[res(i64, E)]`); otherwise they are
    /// inferred from the field values (#151).
    fn infer_struct_lit(
        &mut self,
        name: &str,
        fields: &[crate::ast::FieldInit],
        span: &Span,
        expected: Option<&TypeExpr>,
    ) -> TypeExpr {
        if self.sealed.contains(name) && !self.may_write_sealed(span) {
            self.error_with_hint(
                format!(
                    "cannot build a `{}` with a struct literal outside the prelude",
                    name
                ),
                span.clone(),
                sealed_hint(name),
            );
        }
        let Some(decl) = self.struct_decls.get(name).cloned() else {
            for f in fields {
                self.infer_expr(&f.value);
            }
            return TypeExpr::Named(name.to_string());
        };
        let type_params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
        let field_ty = |field: &str| decl.fields.iter().find(|d| d.name == field).map(|d| &d.ty);
        let unknown_field = |this: &mut Self, f: &crate::ast::FieldInit| {
            this.error(
                format!("struct `{}` has no field `{}`", name, f.name),
                f.span.clone(),
            );
        };
        // The field values' types, and the type arguments.
        let (values, type_args): (Vec<Option<TypeExpr>>, Vec<TypeExpr>) = match expected {
            Some(TypeExpr::NamedGeneric(n, args))
                if n == name && args.len() == type_params.len() =>
            {
                let subst = build_type_subst(&type_params, args);
                let values = fields
                    .iter()
                    .map(|f| match field_ty(&f.name) {
                        Some(ty) => Some(self.infer_expected(&f.value, &substitute(ty, &subst))),
                        None => {
                            self.infer_expr(&f.value);
                            None
                        }
                    })
                    .collect();
                (values, args.clone())
            }
            _ => {
                let mut subst: HashMap<String, TypeExpr> = HashMap::new();
                let values = fields
                    .iter()
                    .map(|f| {
                        let field = field_ty(&f.name).cloned();
                        let val_ty = match &field {
                            // A plain field's declared type is expected.
                            Some(ty) if type_params.is_empty() => self.infer_expected(&f.value, ty),
                            _ => self.infer_expr(&f.value),
                        };
                        let field = field?;
                        unify_generic(&field, &val_ty, &type_params, &mut subst);
                        Some(val_ty)
                    })
                    .collect();
                let args = type_params
                    .iter()
                    .map(|p| {
                        subst
                            .get(p)
                            .cloned()
                            .unwrap_or_else(|| TypeExpr::Named(p.clone()))
                    })
                    .collect();
                (values, args)
            }
        };
        let subst = build_type_subst(&type_params, &type_args);
        for (f, value) in fields.iter().zip(values) {
            match (field_ty(&f.name), value) {
                (Some(ty), Some(val_ty)) => {
                    let ty = substitute(ty, &subst);
                    if !self.types_compatible(&ty, &val_ty) {
                        self.error_type_mismatch(&ty, &val_ty, &f.value.span());
                    }
                }
                _ => unknown_field(self, f),
            }
        }
        // Every field must be given exactly once (#191): an omitted field
        // would be silently zero-filled by the C compound literal, and a
        // repeated one silently overrides the first value.
        let mut seen: Vec<&str> = Vec::new();
        for f in fields {
            if seen.contains(&f.name.as_str()) {
                self.error(
                    format!("field `{}` is given more than once in `{}`", f.name, name),
                    f.span.clone(),
                );
            } else {
                seen.push(&f.name);
            }
        }
        let missing: Vec<&str> = decl
            .fields
            .iter()
            .map(|d| d.name.as_str())
            .filter(|d| !seen.contains(d))
            .collect();
        if !missing.is_empty() {
            let list = missing
                .iter()
                .map(|m| format!("`{m}`"))
                .collect::<Vec<_>>()
                .join(", ");
            self.error_with_hint(
                format!(
                    "missing field{} {} in struct literal of `{}`",
                    if missing.len() == 1 { "" } else { "s" },
                    list,
                    name
                ),
                span.clone(),
                "every field must be given a value; fastC does not zero-fill omitted fields",
            );
        }
        if type_params.is_empty() {
            return TypeExpr::Named(name.to_string());
        }
        let generic = TypeExpr::NamedGeneric(name.to_string(), type_args);
        self.reject_array_types(&generic, span);
        generic
    }

    /// The types an `if let` binds in its then and else branches, for a
    /// scrutinee of type `ty`. Reports a scrutinee of the wrong kind.
    fn if_let_types(
        &mut self,
        pattern: crate::ast::LetPattern,
        ty: &TypeExpr,
        span: &Span,
    ) -> (TypeExpr, TypeExpr) {
        use crate::ast::LetPattern as P;
        match (pattern, ty) {
            (P::UnwrapChecked | P::Some, TypeExpr::Opt(inner)) => {
                ((**inner).clone(), TypeExpr::Void)
            }
            (P::UnwrapChecked | P::Ok, TypeExpr::Res(ok, err)) => ((**ok).clone(), (**err).clone()),
            (P::Err, TypeExpr::Res(ok, err)) => ((**err).clone(), (**ok).clone()),
            // Reported already (an unresolved name).
            (_, TypeExpr::Void) => (TypeExpr::Void, TypeExpr::Void),
            (P::UnwrapChecked, _) => {
                self.error(
                    format!("if-let requires opt or res type, got `{}`", ty),
                    span.clone(),
                );
                (TypeExpr::Void, TypeExpr::Void)
            }
            // The wrong pattern for the scrutinee: report it, and bind the
            // payload anyway so its uses don't report follow-on errors.
            (P::Some, TypeExpr::Res(ok, _)) => {
                self.error_with_hint(
                    format!("`if let some(..)` needs an `opt` value, got `{}`", ty),
                    span.clone(),
                    "a `res` is matched with `if let ok(v) = r` or `if let err(e) = r`",
                );
                ((**ok).clone(), TypeExpr::Void)
            }
            (P::Ok | P::Err, TypeExpr::Opt(inner)) => {
                self.error_with_hint(
                    format!(
                        "`if let {}(..)` needs a `res` value, got `{}`",
                        if pattern == P::Ok { "ok" } else { "err" },
                        ty
                    ),
                    span.clone(),
                    "an `opt` is matched with `if let some(v) = o`",
                );
                ((**inner).clone(), TypeExpr::Void)
            }
            (P::Some, _) => {
                self.error(
                    format!("`if let some(..)` needs an `opt` value, got `{}`", ty),
                    span.clone(),
                );
                (TypeExpr::Void, TypeExpr::Void)
            }
            (P::Ok | P::Err, _) => {
                self.error(
                    format!(
                        "`if let {}(..)` needs a `res` value, got `{}`",
                        if pattern == P::Ok { "ok" } else { "err" },
                        ty
                    ),
                    span.clone(),
                );
                (TypeExpr::Void, TypeExpr::Void)
            }
        }
    }

    /// Record `ty` for `expr` in the current function's table.
    fn record_type(&mut self, expr: &Expr, ty: &TypeExpr) {
        // Later passes see the program with `untrusted` erased (RFC 0025).
        let erased;
        let ty = if crate::untrusted::contains(ty) {
            self.saw_untrusted = true;
            erased = crate::untrusted::erase(ty);
            &erased
        } else {
            ty
        };
        if let Some(f) = &self.current_fn {
            self.types.function_mut(f).record(expr, ty);
        }
    }

    fn infer_expr_untracked(&mut self, expr: &Expr) -> TypeExpr {
        match expr {
            Expr::IntLit { .. } => TypeExpr::Primitive(PrimitiveType::I32), // Default to i32
            Expr::FloatLit { value, raw, span } => {
                // A literal too large for `f64` would be infinity in Rust
                // and an out-of-range constant (a warning, then infinity)
                // in C: refused, so the value the verifier reads is the
                // one the C compiler computes (RFC 0020).
                if !value.is_finite() {
                    self.error_with_hint(
                        format!("float literal `{}` is too large for `f64`", raw),
                        span.clone(),
                        "the largest finite `f64` is about 1.7976931348623157e308; for an \
                         infinity, divide in an IEEE float type (`cast(f64ieee, 1.0) / \
                         cast(f64ieee, 0.0)`) or use `bit_cast(f64, 0x7ff0000000000000)`",
                    );
                }
                TypeExpr::Primitive(PrimitiveType::F64) // Default to f64
            }
            Expr::BoolLit { .. } => TypeExpr::Primitive(PrimitiveType::Bool),
            Expr::CStr { .. } => TypeExpr::Raw(Box::new(TypeExpr::Primitive(PrimitiveType::U8))),
            Expr::Bytes { .. } => TypeExpr::Slice(Box::new(TypeExpr::Primitive(PrimitiveType::U8))),

            Expr::Ident { name, span } => {
                // Qualified path: walk `::` segments through module
                // scopes. The leaf symbol's type carries through.
                let sym = if name.contains("::") {
                    self.lookup_path(name)
                } else {
                    self.symbols.lookup(name).cloned()
                };
                let Some(sym) = sym else {
                    return TypeExpr::Void; // Error already reported during resolution
                };
                if sym.kind == SymbolKind::Constant
                    && self.callee_span.as_ref() != Some(span)
                    && let Some(ty) = self.check_variant_value(name, span)
                {
                    return ty;
                }
                if matches!(sym.kind, SymbolKind::Function { variadic: true, .. })
                    && self.callee_span.as_ref() != Some(span)
                {
                    let written = self.as_written(name, span).to_string();
                    self.error_with_hint(
                        format!(
                            "variadic extern function '{}' can only be called, not used as a \
                             value",
                            written
                        ),
                        span.clone(),
                        "a fastC function type can't express `...`; call it directly, or wrap \
                         the call in a fastC function with a fixed parameter list",
                    );
                }
                sym.ty
            }

            Expr::Binary { .. } | Expr::Unary { .. } => self.infer_hinted(expr, None),

            Expr::Paren { inner, .. } => self.infer_expr(inner),

            Expr::Call { callee, args, span } => {
                // Stage 1.0: method-call shape `x.method(args)` parses as a
                // Call whose callee is a Field. Look up the method via the
                // lifted free function `Type_method` and typecheck as a
                // regular call with the receiver as the first argument.
                if let Expr::Field { base, field, .. } = callee.as_ref() {
                    let recv_ty = self.infer_expr(base);
                    // A method of an untrusted receiver is found by its
                    // type; the receiver is then checked like an argument
                    // (RFC 0025).
                    let type_name = type_name_of(
                        &crate::untrusted::payload(&recv_ty).unwrap_or_else(|| recv_ty.clone()),
                    );
                    if let Some(type_name) = type_name {
                        // First: try the concrete-type path — look up the
                        // lifted `Type_method` free function.
                        // A module's type is named by its path (`m::P`),
                        // and its methods are lifted into the module
                        // (`m::P_get`, issue #125).
                        let method_fn = format!("{}_{}", type_name, field);
                        let method_sym = if method_fn.contains("::") {
                            self.lookup_path(&method_fn)
                        } else {
                            self.symbols.lookup(&method_fn).cloned()
                        };
                        if let Some(sym) = method_sym {
                            return self
                                .check_method_call(field, &sym.ty, &recv_ty, base, args, span);
                        }

                        // Second: if the receiver type names a bounded type
                        // parameter, look up the method in each bound trait
                        // and use the trait's prototype signature for
                        // typecheck. Mono later rewrites the call to the
                        // concrete `Type_method` after specialization.
                        if let Some(SymbolKind::TypeParam { bounds }) =
                            self.symbols.lookup(&type_name).map(|s| s.kind.clone())
                        {
                            let mut found: Option<(String, crate::ast::FnProto)> = None;
                            for bound in &bounds {
                                if let Some(tr) = self.traits.get(bound)
                                    && let Some(proto) =
                                        tr.methods.iter().find(|p| p.name == *field)
                                {
                                    found = Some((bound.clone(), proto.clone()));
                                    break;
                                }
                            }
                            if let Some((_bound_name, proto)) = found {
                                // Build the trait method's effective fn type
                                // with `Self` substituted to the type-param's
                                // own name. We *do not* sub to a concrete
                                // type here — that's mono's job.
                                let mut subst: HashMap<String, TypeExpr> = HashMap::new();
                                subst
                                    .insert("Self".to_string(), TypeExpr::Named(type_name.clone()));
                                let method_ty = TypeExpr::Fn {
                                    is_unsafe: proto.is_unsafe,
                                    params: proto
                                        .params
                                        .iter()
                                        .map(|p| substitute(&p.ty, &subst))
                                        .collect(),
                                    ret: Box::new(substitute(&proto.return_type, &subst)),
                                };
                                return self.check_method_call(
                                    field, &method_ty, &recv_ty, base, args, span,
                                );
                            }
                            // Bounded type param but no matching trait method.
                            self.error(
                                format!(
                                    "no method '{}' on type parameter '{}': bounds = {:?}",
                                    field, type_name, bounds
                                ),
                                span.clone(),
                            );
                            return TypeExpr::Void;
                        }

                        // Concrete type with no matching method.
                        self.error(
                            format!("no method '{}' on type '{}'", field, type_name),
                            span.clone(),
                        );
                        return TypeExpr::Void;
                    }
                    // Fall through to the regular Field error path if the
                    // receiver type is not a struct or bounded type-param.
                }

                // `E_V(a, b)`: a variant constructor (RFC 0011).
                if let Expr::Ident { name, .. } = callee.as_ref()
                    && let Some(ty) = self.check_constructor(name, callee, args, span, None)
                {
                    return ty;
                }

                // Detect generic callees: look the identifier up directly so
                // we can read `generic_params`. Non-Ident callees (rare —
                // e.g. function pointer values) fall through to the existing
                // path which has no generics.
                let (generic_params, variadic): (Vec<String>, bool) = match callee.as_ref() {
                    Expr::Ident { name, .. } => {
                        let resolved = if name.contains("::") {
                            self.lookup_path(name).map(|s| s.kind.clone())
                        } else {
                            self.symbols.lookup(name).map(|s| s.kind.clone())
                        };
                        match resolved {
                            Some(SymbolKind::Function {
                                generic_params,
                                variadic,
                                ..
                            }) => (generic_params, variadic),
                            _ => (Vec::new(), false),
                        }
                    }
                    _ => (Vec::new(), false),
                };

                let outer_callee = self.callee_span.replace(callee.span());
                let callee_ty = self.infer_expr(callee);
                self.callee_span = outer_callee;
                let callee_ty = if self.reject_untrusted(&callee_ty, callee, "a function to call") {
                    crate::untrusted::erase(&callee_ty)
                } else {
                    callee_ty
                };

                match callee_ty {
                    TypeExpr::Fn {
                        is_unsafe,
                        params,
                        ret,
                    } => {
                        // Check unsafe
                        if is_unsafe && !self.safety.is_unsafe() {
                            self.error_with_hint(
                                "call to unsafe function requires unsafe block".to_string(),
                                span.clone(),
                                "wrap the call in an unsafe block: unsafe { ... }",
                            );
                        }

                        // Check argument count. A variadic extern takes
                        // its named parameters and any number more (#181).
                        let arity_ok = if variadic {
                            args.len() >= params.len()
                        } else {
                            args.len() == params.len()
                        };
                        if !arity_ok {
                            let callee_name = match callee.as_ref() {
                                Expr::Ident { name, span } => {
                                    format!("'{}'", self.as_written(name, span))
                                }
                                _ => "function".to_string(),
                            };
                            let signature = if variadic {
                                format!(
                                    "{}fn({}, ...) -> {}",
                                    if is_unsafe { "unsafe " } else { "" },
                                    params
                                        .iter()
                                        .map(|p| p.to_string())
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                    ret
                                )
                            } else {
                                TypeExpr::Fn {
                                    is_unsafe,
                                    params: params.clone(),
                                    ret: ret.clone(),
                                }
                                .to_string()
                            };
                            let message = format!(
                                "{} takes {}{} argument{} but {} {} given",
                                callee_name,
                                if variadic { "at least " } else { "" },
                                params.len(),
                                if params.len() == 1 { "" } else { "s" },
                                args.len(),
                                if args.len() == 1 { "was" } else { "were" },
                            );
                            let missing_cap = params.iter().find_map(capability_name);
                            let hint = match missing_cap {
                                Some(cap) if args.len() < params.len() => format!(
                                    "signature is `{}`. It needs a capability: take `c: ref({})` \
                                     as a parameter of the calling function and pass it through; \
                                     only `main` can mint capabilities, with \
                                     `let caps: Caps = caps::init();` and `addr(caps.{})`",
                                    signature,
                                    cap,
                                    capability_field(&cap)
                                ),
                                _ => format!("signature is `{}`", signature),
                            };
                            self.error_with_hint(message, span.clone(), hint);
                            // Matching the remaining arguments up by position
                            // would only produce follow-on mismatches.
                            return *ret;
                        }

                        // Generic call: unify formal parameter types against
                        // actual arg types to build a type-substitution
                        // (`T -> i32`, …), then substitute in the return type.
                        if !generic_params.is_empty() {
                            let mut subst: HashMap<String, TypeExpr> = HashMap::new();
                            // A literal argument waits for the others (RFC
                            // 0010): where they fix its parameter's type
                            // (`vec::push(addrm(v), 1)` for a `Vec[u8]`), it
                            // takes that type; where only it decides
                            // (`vec::new(0)`), it keeps its own.
                            let deferred =
                                |arg: &Expr| !self.in_contract && shorthand::literal_only(arg);
                            let late: Vec<bool> = args.iter().map(deferred).collect();
                            for ((arg, param_ty), late) in args.iter().zip(params.iter()).zip(&late)
                            {
                                if !late {
                                    let arg_ty = self.infer_expr(arg);
                                    unify_generic(param_ty, &arg_ty, &generic_params, &mut subst);
                                }
                            }
                            for ((arg, param_ty), late) in args.iter().zip(params.iter()).zip(&late)
                            {
                                if *late {
                                    let arg_ty = self.infer_generic_arg(
                                        arg,
                                        param_ty,
                                        &generic_params,
                                        &subst,
                                    );
                                    unify_generic(param_ty, &arg_ty, &generic_params, &mut subst);
                                }
                            }
                            if let (Some(caller), Expr::Ident { name, .. }) =
                                (self.current_fn.clone(), callee.as_ref())
                            {
                                let callee_in_prelude = self
                                    .lookup_path(name)
                                    .or_else(|| self.symbols.lookup(name).cloned())
                                    .is_some_and(|s| {
                                        s.span.start >= crate::diag::files::PRELUDE_BASE
                                    });
                                self.generic_calls.push(moves::GenericCall {
                                    caller,
                                    caller_params: self.current_generics.clone(),
                                    callee: name.replace("::", "__"),
                                    callee_written: name.clone(),
                                    callee_in_prelude,
                                    subst: subst.clone(),
                                    span: span.clone(),
                                });
                            }
                            for param in &generic_params {
                                if let Some(arg_ty) = subst.get(param) {
                                    self.reject_writable_type_arg(param, arg_ty, span);
                                    self.reject_untrusted_type_arg(callee, param, arg_ty, span);
                                }
                                if let Some(arg_ty @ TypeExpr::Arr(..)) = subst.get(param) {
                                    let arg_ty = arg_ty.clone();
                                    self.reject_array_payload(
                                        &format!("a type argument ({param} = {arg_ty})"),
                                        span,
                                    );
                                }
                            }

                            // After unification, verify each formal type (post-substitution)
                            // is actually compatible with the actual arg type — catches
                            // cases like passing different types for the same T.
                            for ((arg, param_ty), late) in args.iter().zip(params.iter()).zip(&late)
                            {
                                let arg_ty = if *late {
                                    self.infer_generic_arg(arg, param_ty, &generic_params, &subst)
                                } else {
                                    self.infer_expr(arg)
                                };
                                let expected = substitute(param_ty, &subst);
                                if !self.types_compatible(&expected, &arg_ty) {
                                    self.error_type_mismatch(&expected, &arg_ty, &arg.span());
                                }
                            }

                            let unbound: Vec<&String> = generic_params
                                .iter()
                                .filter(|p| !subst.contains_key(*p))
                                .collect();
                            if shorthand::mentions(&ret, &unbound) {
                                self.unresolved_generic = true;
                            }
                            return substitute(&ret, &subst);
                        }

                        // Check argument types
                        for (arg, param_ty) in args.iter().zip(params.iter()) {
                            let arg_ty = self.infer_expected(arg, param_ty);
                            if !self.types_compatible(param_ty, &arg_ty) {
                                self.error_type_mismatch(param_ty, &arg_ty, &arg.span());
                            }
                        }
                        if variadic {
                            for (i, arg) in args.iter().enumerate().skip(params.len()) {
                                let arg_ty = self.infer_expr(arg);
                                // Handing untrusted data to C decides nothing.
                                let arg_ty = crate::untrusted::erase(&arg_ty);
                                self.check_variadic_arg(&arg_ty, i, &arg.span());
                            }
                        }

                        *ret
                    }
                    _ => {
                        self.error(
                            format!("cannot call non-function type `{}`", callee_ty),
                            span.clone(),
                        );
                        TypeExpr::Void
                    }
                }
            }

            Expr::Field { base, field, span } => {
                let base_ty = self.infer_expr(base);
                // A field of untrusted data is untrusted; the length of an
                // untrusted slice or `Vec` is the size of the buffer, so it
                // is trusted (RFC 0025).
                let through_mref = match &base_ty {
                    TypeExpr::Mref(t) => (**t).clone(),
                    t => t.clone(),
                };
                if let Some(inner) = crate::untrusted::payload(&through_mref) {
                    let ty = self.field_type(&inner, field, span);
                    let core = match &inner {
                        TypeExpr::Ref(t) | TypeExpr::Mref(t) => (**t).clone(),
                        t => t.clone(),
                    };
                    let sized = matches!(&core, TypeExpr::Slice(_))
                        || matches!(&core, TypeExpr::NamedGeneric(n, _) if n == "Vec");
                    return if field == "len" && sized {
                        ty
                    } else {
                        crate::untrusted::wrap(ty)
                    };
                }
                self.field_type(&base_ty, field, span)
            }

            Expr::Addr { operand, span } => {
                let operand_ty = self.infer_expr(operand);
                self.check_addressable(operand, span);
                // `ref(untrusted(T))` is `untrusted(ref(T))`.
                crate::untrusted::norm(&TypeExpr::Ref(Box::new(operand_ty)))
            }

            Expr::AddrM { operand, span } => {
                let operand_ty = self.infer_expr(operand);
                self.check_addressable(operand, span);
                // Not embedded data (RFC 0026), a constant, nor an element
                // of a constant table (RFC 0022): `static const` in C.
                if !self.reject_embed_write(operand, span) {
                    self.check_const_place(operand, span, "take a mutable reference to");
                }
                self.reject_slice_len_write(operand, span);
                self.reject_sealed_field_write(operand, span, "take a mutable reference to");
                if let Some(alias) = self.refined_field_of(operand) {
                    self.error_with_hint(
                        format!(
                            "can't take a mutable reference to a field of refined type `{}`",
                            alias.replace("__", "::")
                        ),
                        span.clone(),
                        "a write through the reference would bypass the refinement check; \
                         assign the field directly",
                    );
                }
                TypeExpr::Mref(Box::new(operand_ty))
            }

            Expr::Deref { operand, span } => {
                let operand_ty = self.infer_expr(operand);
                // The target of an untrusted reference is untrusted.
                if let Some(inner) = crate::untrusted::payload(&operand_ty) {
                    let ty = self.deref_type(inner, span);
                    return crate::untrusted::wrap(ty);
                }
                self.deref_type(operand_ty, span)
            }

            Expr::At { base, index, span } => {
                let base_ty = self.infer_expr(base);
                let index_ty = self.infer_expr(index);
                if self.reject_untrusted(&index_ty, index, "an index") {
                    let base_ty = crate::untrusted::erase(&base_ty);
                    return self.element_type(base_ty, span);
                }
                // Index must be usize
                if !matches!(index_ty, TypeExpr::Primitive(PrimitiveType::Usize)) {
                    // Allow any integer for now
                    if !self.is_integer(&index_ty) {
                        self.error(
                            format!("index must be integer, got `{}`", index_ty),
                            span.clone(),
                        );
                    }
                }
                // An element of untrusted data is untrusted.
                if let Some(inner) = crate::untrusted::payload(&base_ty) {
                    let ty = self.element_type(inner, span);
                    return crate::untrusted::wrap(ty);
                }
                self.element_type(base_ty, span)
            }

            Expr::ArrayLit { elems, count, span } => {
                self.infer_array_lit(elems, count.as_deref(), span, None)
            }

            Expr::SubSlice { base, lo, hi, span } => self.infer_sub_slice(base, lo, hi, span),

            Expr::Cast { ty, expr, span } => {
                let expr_ty = self.infer_expr(expr);
                // A cast between untrusted types keeps the data untrusted; a
                // cast to a trusted type would launder it (RFC 0025).
                match (
                    crate::untrusted::payload(&expr_ty),
                    crate::untrusted::payload(ty),
                ) {
                    (Some(_), None) => {
                        let what = format!("the operand of a cast to `{}`", ty);
                        self.reject_untrusted(&expr_ty, expr, &what);
                        ty.clone()
                    }
                    (from, Some(to)) => {
                        let from = from.unwrap_or(expr_ty);
                        crate::untrusted::wrap(self.cast_type(&from, &to, span))
                    }
                    (None, None) => self.cast_type(&expr_ty, ty, span),
                }
            }

            Expr::SizeOf { .. } => TypeExpr::Primitive(PrimitiveType::Usize),

            Expr::None { ty, span } => {
                self.reject_array_types(&TypeExpr::Opt(Box::new(ty.clone())), span);
                TypeExpr::Opt(Box::new(ty.clone()))
            }

            // `null(raw(T))` / `null(rawm(T))` (#176): a null raw pointer.
            // Safe: a raw pointer can only be dereferenced in `unsafe`.
            Expr::Null { ty, span } => {
                if !matches!(ty, TypeExpr::Raw(_) | TypeExpr::Rawm(_)) {
                    self.error_with_hint(
                        format!("`null` needs a raw pointer type, got `{}`", ty),
                        span.clone(),
                        "write `null(raw(T))` or `null(rawm(T))`. `ref` / `mref` are never \
                         null; for a value that may be absent, use `opt(T)` and `none(T)`",
                    );
                }
                ty.clone()
            }

            Expr::Some { value, span } => {
                let inner_ty = self.infer_expr(value);
                if matches!(inner_ty, TypeExpr::Arr(..)) {
                    self.reject_array_payload("held by an `opt`", span);
                }
                TypeExpr::Opt(Box::new(inner_ty))
            }

            Expr::Ok { value, span } => {
                let inner_ty = self.infer_expr(value);
                if matches!(inner_ty, TypeExpr::Arr(..)) {
                    self.reject_array_payload("held by a `res`", span);
                }
                // We don't know the error type, use void as placeholder
                TypeExpr::Res(Box::new(inner_ty), Box::new(TypeExpr::Void))
            }

            Expr::Err { value, span } => {
                let inner_ty = self.infer_expr(value);
                if matches!(inner_ty, TypeExpr::Arr(..)) {
                    self.reject_array_payload("held by a `res`", span);
                }
                // We don't know the ok type, use void as placeholder
                TypeExpr::Res(Box::new(TypeExpr::Void), Box::new(inner_ty))
            }

            Expr::IsVariant {
                value,
                variant,
                span,
            } => {
                self.check_is_variant(value, variant, span);
                TypeExpr::Primitive(PrimitiveType::Bool)
            }

            Expr::Is { tag, value, span } => {
                let ty = self.infer_expr(value);
                let what = format!("the operand of `is_{}`", tag.keyword());
                if self.reject_untrusted(&ty, value, &what) {
                    return TypeExpr::Primitive(PrimitiveType::Bool);
                }
                let fits = match &ty {
                    TypeExpr::Opt(_) => tag.is_opt(),
                    TypeExpr::Res(..) => !tag.is_opt(),
                    TypeExpr::Void => true,
                    _ => false,
                };
                if !fits {
                    let (want, hint) = if tag.is_opt() {
                        (
                            "an `opt`",
                            "a `res` is tested with `is_ok(r)` / `is_err(r)`",
                        )
                    } else {
                        (
                            "a `res`",
                            "an `opt` is tested with `is_some(o)` / `is_none(o)`",
                        )
                    };
                    let message =
                        format!("`is_{}` needs {} value, got `{}`", tag.keyword(), want, ty);
                    if matches!(ty, TypeExpr::Opt(_) | TypeExpr::Res(..)) {
                        self.error_with_hint(message, span.clone(), hint);
                    } else {
                        self.error(message, span.clone());
                    }
                }
                TypeExpr::Primitive(PrimitiveType::Bool)
            }

            Expr::FloatFn { op, value, span } => self.check_float_fn(op, value, span),

            Expr::UnwrapOr {
                value,
                default,
                span,
            } => {
                let ty = self.infer_expr(value);
                let ty = if self.reject_untrusted(&ty, value, "the value of `unwrap_or`") {
                    crate::untrusted::erase(&ty)
                } else {
                    ty
                };
                let payload = match &ty {
                    TypeExpr::Opt(inner) | TypeExpr::Res(inner, _) => (**inner).clone(),
                    TypeExpr::Void => {
                        self.infer_expr(default);
                        return TypeExpr::Void;
                    }
                    _ => {
                        self.error(
                            format!("`unwrap_or` needs an `opt` or `res` value, got `{}`", ty),
                            span.clone(),
                        );
                        self.infer_expr(default);
                        return TypeExpr::Void;
                    }
                };
                let default_ty = self.infer_expected(default, &payload);
                if !self.types_compatible(&payload, &default_ty) {
                    self.error_type_mismatch(&payload, &default_ty, &default.span());
                }
                payload
            }

            Expr::StructLit { name, fields, span } => {
                self.infer_struct_lit(name, fields, span, None)
            }

            Expr::IntFn { op, args, span } => self.int_fn_ty(op, args, span),

            // Lifted by desugar before typecheck runs.
            Expr::Closure { .. } => {
                unreachable!("Closure should have been lifted by desugar before typecheck")
            }
            // A quantifier inside an operand the body's rules type (the
            // resolver allows one only in a specification, RFC 0012).
            Expr::Quant {
                kind,
                var,
                lo,
                hi,
                body,
                span,
                ..
            } => self.quant_ty(*kind, var, lo, hi, body, span, contracts::Clause::Assert),
        }
    }

    /// The type of field `field` of a value of type `base_ty` (one level
    /// of `ref` / `mref` is looked through).
    fn field_type(&mut self, base_ty: &TypeExpr, field: &str, span: &Span) -> TypeExpr {
        let core_ty = match base_ty {
            TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => (**inner).clone(),
            other => other.clone(),
        };
        match &core_ty {
            // A slice's length (#155, since 1.4): read-only, like
            // `Vec`'s `.len`, also through a `ref` / `mref`.
            TypeExpr::Slice(_) if field == "len" => TypeExpr::Primitive(PrimitiveType::Usize),
            // A `Str`'s length in bytes (RFC 0017, since 1.6): read-only,
            // like `Vec`'s `.len`; `s.data.len`.
            TypeExpr::Named(n) if n == crate::ast::STR_TYPE && field == "len" => {
                TypeExpr::Primitive(PrimitiveType::Usize)
            }
            TypeExpr::Slice(_) => {
                self.error_with_hint(
                    format!("no field '{}' on a slice", field),
                    span.clone(),
                    "a slice has one field, its length: `s.len` (a `usize`); read \
                     elements with `at(s, i)`",
                );
                TypeExpr::Void
            }
            TypeExpr::Named(struct_name) => {
                if let Some(struct_decl) = self.struct_decls.get(struct_name).cloned() {
                    if let Some(field_decl) = struct_decl.fields.iter().find(|f| f.name == *field) {
                        return field_decl.ty.clone();
                    }
                    self.error(
                        format!("no field '{}' on struct '{}'", field, struct_name),
                        span.clone(),
                    );
                    return TypeExpr::Void;
                }
                // Unknown struct — fall through to error
                self.error(
                    format!("field access on unknown type '{}'", struct_name),
                    span.clone(),
                );
                TypeExpr::Void
            }
            TypeExpr::NamedGeneric(struct_name, type_args) => {
                if let Some(struct_decl) = self.struct_decls.get(struct_name).cloned() {
                    if struct_decl.generics.len() != type_args.len() {
                        self.error(
                            format!(
                                "type argument count mismatch on '{}': expected {}, got {}",
                                struct_name,
                                struct_decl.generics.len(),
                                type_args.len()
                            ),
                            span.clone(),
                        );
                        return TypeExpr::Void;
                    }
                    let subst: HashMap<String, TypeExpr> = struct_decl
                        .generics
                        .iter()
                        .zip(type_args.iter())
                        .map(|(p, a)| (p.name.clone(), a.clone()))
                        .collect();
                    if let Some(field_decl) = struct_decl.fields.iter().find(|f| f.name == *field) {
                        return substitute(&field_decl.ty, &subst);
                    }
                    self.error(
                        format!("no field '{}' on struct '{}'", field, struct_name),
                        span.clone(),
                    );
                    return TypeExpr::Void;
                }
                TypeExpr::Void
            }
            _ => {
                self.error(
                    format!("field access on non-struct type `{}`", base_ty),
                    span.clone(),
                );
                TypeExpr::Void
            }
        }
    }

    /// The type `deref(e)` reads, for an `e` of type `operand_ty`.
    fn deref_type(&mut self, operand_ty: TypeExpr, span: &Span) -> TypeExpr {
        match operand_ty {
            TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => *inner,
            TypeExpr::Raw(inner) | TypeExpr::Rawm(inner) => {
                // Deref of raw pointer requires unsafe
                if !self.safety.is_unsafe() {
                    self.error_with_hint(
                        "dereference of raw pointer requires unsafe block".to_string(),
                        span.clone(),
                        "after checking the pointer is valid, wrap the statement containing `deref(p)` in `unsafe { ... }`",
                    );
                }
                *inner
            }
            _ => {
                self.error(
                    format!("cannot dereference non-pointer type `{}`", operand_ty),
                    span.clone(),
                );
                TypeExpr::Void
            }
        }
    }

    /// The element type `at(e, i)` reads, for an `e` of type `base_ty`.
    fn element_type(&mut self, base_ty: TypeExpr, span: &Span) -> TypeExpr {
        // A `Vec[T]` / `Str`, or a reference to one, in a contract clause
        // (RFC 0017, since 1.6): its element `index`, of a type that owns
        // nothing (integers, `bool`).
        if let Some(elem) = crate::ast::container_elem(&base_ty) {
            if !self.in_contract {
                self.error_with_hint(
                    format!(
                        "`at` reads an element of `{}` only in a contract clause",
                        base_ty
                    ),
                    span.clone(),
                    "in code, read elements with `vec::get(addr(v), i)` (or \
                     `str::byte_at`), or view the vector as a slice: \
                     `vec::as_bytes(addrm(v))` (RFC 0017)",
                );
                // The element's type, so nothing else cascades.
                return elem;
            }
            if !(self.is_integer(&elem) || self.is_bool(&elem)) {
                self.error_with_hint(
                    format!(
                        "a contract can read the elements of a vector of integers or \
                         `bool`, not of `{}`",
                        elem
                    ),
                    span.clone(),
                    "state the property over the vector's length, or over a \
                     helper's integer result",
                );
                return TypeExpr::Void;
            }
            return elem;
        }
        match base_ty {
            TypeExpr::Slice(inner) => *inner,
            TypeExpr::Arr(inner, _) => *inner,
            TypeExpr::Raw(inner) | TypeExpr::Rawm(inner) => {
                if !self.safety.is_unsafe() {
                    self.error(
                        "indexing a raw pointer requires unsafe block".to_string(),
                        span.clone(),
                    );
                }
                *inner
            }
            _ => {
                self.error(
                    format!("cannot index non-array type `{}`", base_ty),
                    span.clone(),
                );
                TypeExpr::Void
            }
        }
    }

    /// Check `cast(ty, e)` for an `e` of type `expr_ty`; its type is `ty`.
    fn cast_type(&mut self, expr_ty: &TypeExpr, ty: &TypeExpr, span: &Span) -> TypeExpr {
        // Check that cast is valid
        if !self.can_cast(expr_ty, ty) {
            self.error(
                format!("cannot cast `{}` to `{}`", expr_ty, ty),
                span.clone(),
            );
        } else if matches!(expr_ty, TypeExpr::Ref(_) | TypeExpr::Mref(_))
            && !self.safety.is_unsafe()
        {
            // A raw pointer made from a reference is not tracked
            // (no lifetime, no bounds), and safe prelude functions
            // read the C strings they are given: only `unsafe`
            // code may make one (#217, RFC 0008).
            self.error_with_hint(
                format!("casting `{}` to `{}` requires an unsafe block", expr_ty, ty),
                span.clone(),
                "a raw pointer made from a reference outlives nothing and is not \
                 bounds-checked; keep the reference (`ref` / `mref` / a slice), or make \
                 the raw pointer inside `unsafe { ... }` where you answer for it",
            );
        }

        ty.clone()
    }

    // === Type compatibility checks ===

    /// Walk a `::`-qualified path through nested module scopes and
    /// return the leaf symbol when the full path resolves. Mirrors
    /// `resolve::resolve_path` so qualified calls type-check.
    /// `name` (canonical after qualification: `fs::exists`) as the source
    /// spells it at `span` (`exists` after `use fs::exists;`), for
    /// diagnostics.
    fn as_written<'n>(&'n self, name: &'n str, span: &Span) -> &'n str {
        match self.source.get(span.clone()) {
            Some(text) if name == text || name.ends_with(&format!("::{text}")) => text,
            _ => name,
        }
    }

    fn lookup_path(&self, name: &str) -> Option<crate::resolve::Symbol> {
        let segments: Vec<&str> = name.split("::").collect();
        if segments.is_empty() {
            return None;
        }
        // Paths in the qualified AST are canonical, i.e. from the root
        // module: `m::f` written inside `m` must not find a local `m`.
        let mut sym = match self.symbols.lookup_in_scope(0, segments[0]) {
            Some(root) if matches!(root.kind, SymbolKind::Module { .. }) => root.clone(),
            _ => self.symbols.lookup(segments[0])?.clone(),
        };
        for seg in &segments[1..] {
            match sym.kind {
                crate::resolve::SymbolKind::Module { scope_id } => {
                    sym = self.symbols.lookup_in_scope(scope_id, seg)?.clone();
                }
                _ => return None,
            }
        }
        Some(sym)
    }

    /// Can a value of type `actual` be used where `expected` is? Exact,
    /// except for `untrusted` (RFC 0025): at the top, a trusted value may be
    /// used where an untrusted one is expected (unless it holds a mutable
    /// pointer), never the other way round; a validator and the prelude
    /// read untrusted values as trusted.
    fn types_compatible(&self, expected: &TypeExpr, actual: &TypeExpr) -> bool {
        use crate::untrusted::{erase, has_writable_pointer, norm};
        if self.may_unwrap {
            return self.types_compatible_rec(&erase(expected), &erase(actual));
        }
        let (expected, actual) = (norm(expected), norm(actual));
        match (&expected, &actual) {
            (TypeExpr::Untrusted(e), TypeExpr::Untrusted(a)) => self.types_compatible_rec(e, a),
            (TypeExpr::Untrusted(e), a) => {
                !has_writable_pointer(a)
                    && !self.holds_mref_field(a)
                    && self.types_compatible_rec(e, a)
            }
            _ => self.types_compatible_rec(&expected, &actual),
        }
    }

    /// Does a value of type `ty` hold a mutable reference in a field of a
    /// (non-prelude) struct? Such a value can't be treated as untrusted:
    /// a write through the reference would store untrusted data.
    fn holds_mref_field(&self, ty: &TypeExpr) -> bool {
        let mut seen = HashSet::new();
        self.holds_mref_field_in(ty, &mut seen)
    }

    fn holds_mref_field_in(&self, ty: &TypeExpr, seen: &mut HashSet<String>) -> bool {
        let name = match ty {
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => n,
            TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                return self.holds_mref_field_in(t, seen);
            }
            TypeExpr::Res(a, b) => {
                return self.holds_mref_field_in(a, seen) || self.holds_mref_field_in(b, seen);
            }
            _ => return false,
        };
        // A generic struct or enum is seen once per instantiation:
        // `Opt2[Opt2[mref(i32)]]` holds an `mref` in its inner `Opt2`.
        let args: &[TypeExpr] = match ty {
            TypeExpr::NamedGeneric(_, a) => a,
            _ => &[],
        };
        if self.sealed.contains(name) || !seen.insert(format!("{}{:?}", name, args)) {
            return false;
        }
        // An enum payload is a field too (RFC 0011): `E_W(mref(i32))`.
        // Both are read at the type's arguments: `Box[Inner]` holds the
        // `mref` of `Inner` in its field `v: T` (#422).
        let tys: Vec<TypeExpr> = if let Some(decl) = self.struct_decls.get(name) {
            field_types(decl, args)
        } else if let Some(decl) = self.enum_decls.get(name) {
            payload_types(decl, args)
        } else {
            return false;
        };
        tys.iter()
            .any(|t| crate::untrusted::has_writable_pointer(t) || self.holds_mref_field_in(t, seen))
    }

    /// [`Self::types_compatible`] below the top of a type, where
    /// `untrusted` must match exactly: `mref(T)` is not an
    /// `mref(untrusted(T))`, or a write through it would store untrusted
    /// data into a trusted place.
    fn types_compatible_rec(&self, expected: &TypeExpr, actual: &TypeExpr) -> bool {
        match (expected, actual) {
            (TypeExpr::Void, TypeExpr::Void) => true,
            (TypeExpr::Primitive(a), TypeExpr::Primitive(b)) => a == b,
            (TypeExpr::Named(a), TypeExpr::Named(b)) => a == b,
            (TypeExpr::NamedGeneric(an, aargs), TypeExpr::NamedGeneric(bn, bargs)) => {
                an == bn
                    && aargs.len() == bargs.len()
                    && aargs
                        .iter()
                        .zip(bargs.iter())
                        .all(|(a, b)| self.types_compatible_rec(a, b))
            }
            (TypeExpr::Untrusted(a), TypeExpr::Untrusted(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Ref(a), TypeExpr::Ref(b)) => self.types_compatible_rec(a, b),
            // A mutable reference is also a read-only one: `vec::len(out)`
            // with `out: mref(Vec[u8])` (C converts `T *` to `const T *`).
            (TypeExpr::Ref(a), TypeExpr::Mref(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Mref(a), TypeExpr::Mref(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Raw(a), TypeExpr::Raw(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Rawm(a), TypeExpr::Rawm(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Own(a), TypeExpr::Own(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Slice(a), TypeExpr::Slice(b)) => self.types_compatible_rec(a, b),
            // The lengths too (RFC 0022): an array copy moves `sizeof` the
            // target's type, so a shorter source would be read past its end.
            (TypeExpr::Arr(a, n), TypeExpr::Arr(b, m)) => {
                self.types_compatible_rec(a, b)
                    && match (self.array_len(n), self.array_len(m)) {
                        (Some(x), Some(y)) => x == y,
                        _ => true,
                    }
            }
            (TypeExpr::Opt(a), TypeExpr::Opt(b)) => self.types_compatible_rec(a, b),
            (TypeExpr::Res(a1, a2), TypeExpr::Res(b1, b2)) => {
                self.types_compatible_rec(a1, b1) && self.types_compatible_rec(a2, b2)
            }
            (
                TypeExpr::Fn {
                    is_unsafe: u1,
                    params: p1,
                    ret: r1,
                },
                TypeExpr::Fn {
                    is_unsafe: u2,
                    params: p2,
                    ret: r2,
                },
            ) => {
                u1 == u2
                    && p1.len() == p2.len()
                    && p1
                        .iter()
                        .zip(p2.iter())
                        .all(|(a, b)| self.types_compatible_rec(a, b))
                    && self.types_compatible_rec(r1, r2)
            }
            _ => false,
        }
    }

    fn is_bool(&self, ty: &TypeExpr) -> bool {
        matches!(ty, TypeExpr::Primitive(PrimitiveType::Bool))
    }

    fn is_integer(&self, ty: &TypeExpr) -> bool {
        matches!(
            ty,
            TypeExpr::Primitive(
                PrimitiveType::I8
                    | PrimitiveType::I16
                    | PrimitiveType::I32
                    | PrimitiveType::I64
                    | PrimitiveType::U8
                    | PrimitiveType::U16
                    | PrimitiveType::U32
                    | PrimitiveType::U64
                    | PrimitiveType::Usize
                    | PrimitiveType::Isize
            )
        )
    }

    fn is_numeric(&self, ty: &TypeExpr) -> bool {
        self.is_integer(ty) || is_float(ty)
    }

    fn can_cast(&self, from: &TypeExpr, to: &TypeExpr) -> bool {
        // Allow casts between numeric types
        if self.is_numeric(from) && self.is_numeric(to) {
            return true;
        }

        // Allow casts between pointer types
        matches!(
            (from, to),
            (TypeExpr::Ref(_), TypeExpr::Raw(_))
                | (TypeExpr::Mref(_), TypeExpr::Rawm(_))
                | (TypeExpr::Raw(_), TypeExpr::Raw(_))
                | (TypeExpr::Rawm(_), TypeExpr::Rawm(_))
        )
    }

    /// Is `e` a slice's length, `s.len` (also through a `ref` / `mref`)?
    /// It is read-only: a length that disagreed with the data would make
    /// every bounds check meaningless (#155).
    fn is_slice_len(&mut self, e: &Expr) -> bool {
        let Expr::Field { base, field, .. } = e else {
            return false;
        };
        if field != "len" {
            return false;
        }
        let before = self.errors.len();
        let ty = self.infer_expr(base);
        self.errors.truncate(before);
        let core = match &ty {
            TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => inner.as_ref(),
            other => other,
        };
        matches!(core, TypeExpr::Slice(_))
    }

    /// Reject a write to (or a mutable borrow of) a slice's length.
    fn reject_slice_len_write(&mut self, e: &Expr, span: &Span) -> bool {
        if !self.is_slice_len(e) {
            return false;
        }
        self.error_with_hint(
            "a slice's length is read-only".to_string(),
            span.clone(),
            "assign a whole slice instead (`s = t;`); its length comes with it",
        );
        true
    }

    /// Is code at `span` allowed to write the fields of a sealed prelude
    /// struct? Only the prelude itself, and `unsafe` code (#208).
    fn may_write_sealed(&self, span: &Span) -> bool {
        span.start >= crate::diag::files::PRELUDE_BASE || self.safety.is_unsafe()
    }

    /// Reject a write to (`what` = "assign") or a mutable borrow of a
    /// field of a sealed prelude struct (`Vec`, `HashMap`, ...) outside
    /// the prelude (#208). Reading the fields stays allowed.
    fn reject_sealed_field_write(&mut self, e: &Expr, span: &Span, what: &str) -> bool {
        let Expr::Field { base, field, .. } = e else {
            return false;
        };
        let Some(owner) = self.field_owner(base) else {
            return false;
        };
        if !self.sealed.contains(&owner) || self.may_write_sealed(span) {
            return false;
        }
        self.error_with_hint(
            format!(
                "cannot {} field `{}` of `{}`: its fields are read-only outside the prelude",
                what, field, owner
            ),
            span.clone(),
            sealed_hint(&owner),
        );
        true
    }

    fn check_assignable(&mut self, expr: &Expr, span: &Span) {
        if self.reject_slice_len_write(expr, span) {
            return;
        }
        // Embedded data first: its message names the lock file.
        if self.reject_embed_write(expr, span) {
            return;
        }
        if self.check_const_place(expr, span, "assign to") {
            return;
        }
        if self.reject_sealed_field_write(expr, span, "assign to") {
            return;
        }
        match expr {
            Expr::Ident { .. } => {}
            Expr::Deref { operand, .. } => self.check_writable_through(operand, span),
            Expr::At { base, .. } => self.check_writable_through(base, span),
            Expr::Field { base, .. } => self.check_writable_through(base, span),
            _ => {
                self.error("expression is not assignable".to_string(), span.clone());
            }
        }
    }

    /// Reject a store through a read-only pointer: `p.x = v`,
    /// `at(p, i) = v` or `deref(p) = v` with `p: ref(T)` (or `raw(T)`) lowers to a write
    /// through a `const T*`, which C rejects. Field access auto-derefs
    /// through `ref`/`mref` (#126), so the check follows the place
    /// expression down through fields of values.
    fn check_writable_through(&mut self, base: &Expr, span: &Span) {
        // The base was already inferred while typing the lhs; infer it
        // again without repeating its diagnostics.
        let before = self.errors.len();
        let base_ty = self.infer_expr(base);
        self.errors.truncate(before);
        match base_ty {
            TypeExpr::Ref(_) => self.error_with_hint(
                "cannot assign through a `ref`: it is read-only".to_string(),
                span.clone(),
                "take the parameter as `mref(T)` and pass `addrm(x)` to write through it",
            ),
            TypeExpr::Raw(_) => self.error_with_hint(
                "cannot assign through a `raw` pointer: it is read-only".to_string(),
                span.clone(),
                "use `rawm(T)` for a writable raw pointer",
            ),
            TypeExpr::Mref(_) | TypeExpr::Rawm(_) => {}
            _ => {
                if let Expr::Field { base, .. } = base {
                    self.check_writable_through(base, span);
                }
            }
        }
    }

    /// A generic function is checked for escaping references once, with
    /// its type parameters opaque: it can't write through a `T`. So a
    /// type argument may not hold a writable reference (`mref` to a value
    /// that holds references), which a trait method could write through
    /// (#207, RFC 0007).
    fn reject_writable_type_arg(&mut self, param: &str, arg_ty: &TypeExpr, span: &Span) {
        let info = escape::TypeInfo {
            structs: &self.struct_decls,
            enums: &self.enum_decls,
            params: self.current_generics.clone(),
        };
        if info.writable(arg_ty) != escape::Writable::No {
            self.error_with_hint(
                format!(
                    "type argument `{param} = {arg_ty}` holds a writable reference to \
                     memory that holds references"
                ),
                span.clone(),
                "generic code is checked for escaping references without knowing its type \
                 arguments, so a type argument can't contain an `mref` to a value holding \
                 references; pass the `mref` as its own parameter instead",
            );
        }
    }

    /// Is `place` a constant, or an element or field of one (following
    /// `at` and fields, not pointers)? Then report that it can't be changed
    /// (`what` is done to it), and say so.
    fn check_const_place(&mut self, place: &Expr, span: &Span, what: &str) -> bool {
        let mut p = place;
        loop {
            match p {
                Expr::Paren { inner, .. } => p = inner,
                Expr::At { base, .. } | Expr::Field { base, .. } => p = base,
                Expr::Ident { name, .. } if self.is_const_name(name) => {
                    let whole = std::ptr::eq(p, place);
                    self.error_with_hint(
                        if whole {
                            format!("cannot {} the constant `{}`", what, name)
                        } else {
                            format!("cannot {} part of the constant `{}`", what, name)
                        },
                        span.clone(),
                        "a constant can't change; copy it into a local first \
                         (`let t = TABLE;`) and change the copy",
                    );
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn check_addressable(&mut self, expr: &Expr, span: &Span) {
        match expr {
            Expr::Ident { .. } => {}
            Expr::Deref { .. } => {}
            Expr::At { .. } => {}
            Expr::Field { .. } => {}
            _ => {
                self.error(
                    "cannot take address of expression".to_string(),
                    span.clone(),
                );
            }
        }
    }

    // === FFI validation ===

    /// Validate that a type is allowed in FFI signatures
    /// An argument passed through a C `...` (#181, RFC 0004) must be a
    /// type C's default argument promotions handle: an integer, a float,
    /// `bool` or a raw pointer. Lowering casts each to the C type it is
    /// passed as (`int`, `long long`, `double`, `char *`, `void *`, ...).
    fn check_variadic_arg(&mut self, ty: &TypeExpr, index: usize, span: &Span) {
        let ok = match ty {
            TypeExpr::Void => return, // already reported
            TypeExpr::Primitive(_) | TypeExpr::Raw(_) | TypeExpr::Rawm(_) => true,
            _ => false,
        };
        if !ok {
            self.error_with_hint(
                format!(
                    "argument {} has type `{}`, which can't be passed through `...`",
                    index + 1,
                    ty
                ),
                span.clone(),
                "a variadic C function takes integers, floats, `bool` and raw pointers after \
                 its named parameters. Pass a struct, slice or reference by raw pointer \
                 (`cast(raw(T), addr(x))`), or a field instead",
            );
        }
    }

    fn validate_ffi_type(&mut self, ty: &TypeExpr, span: &Span) {
        match ty {
            TypeExpr::Opt(_) => {
                self.error(
                    "opt(T) is not permitted in extern signatures".to_string(),
                    span.clone(),
                );
            }
            TypeExpr::Res(_, _) => {
                self.error(
                    "res(T, E) is not permitted in extern signatures".to_string(),
                    span.clone(),
                );
            }
            TypeExpr::Named(name) => {
                // Check if it's a struct passed by value without @repr(C)
                if let Some(struct_decl) = self.struct_decls.get(name)
                    && struct_decl.repr != Some(Repr::C)
                {
                    self.error(
                        format!(
                            "struct '{}' passed by value in extern must have @repr(C)",
                            name
                        ),
                        span.clone(),
                    );
                }
                // Note: enums are allowed without @repr as they default to i32
            }
            // Primitives, pointers, slices, void are OK in FFI
            _ => {}
        }
    }

    // === Untrusted data (RFC 0025) ===

    /// Report a use of `expr` (of type `ty`) as `what` when it is
    /// untrusted data outside a validator. Returns whether it reported.
    fn reject_untrusted(&mut self, ty: &TypeExpr, expr: &Expr, what: &str) -> bool {
        if self.may_unwrap || !crate::untrusted::is_untrusted(ty) {
            return false;
        }
        let shown = crate::fmt::expr_to_source(expr);
        let message = format!(
            "untrusted data used as {}: `{}` has type `{}`, and no validator has checked it",
            what,
            shown,
            crate::untrusted::norm(ty)
        );
        let hint = crate::untrusted::validate_hint(ty, &self.validators);
        self.error_with_hint(message, expr.span(), hint);
        true
    }

    /// A generic function can compare, branch on or index its `T`, so
    /// untrusted data may not instantiate a type parameter (unless the
    /// parameter is declared `untrusted(T)`, which binds `T` to the
    /// payload).
    fn reject_untrusted_type_arg(
        &mut self,
        callee: &Expr,
        param: &str,
        arg_ty: &TypeExpr,
        span: &Span,
    ) {
        if self.may_unwrap || !crate::untrusted::contains(arg_ty) {
            return;
        }
        let name = match callee {
            Expr::Ident { name, span } => self.as_written(name, span).to_string(),
            _ => "a generic function".to_string(),
        };
        let hint = format!(
            "inside `{}`, a `{}` could be compared, branched on or used as an index. {}",
            name,
            param,
            crate::untrusted::validate_hint(arg_ty, &self.validators)
        );
        self.error_with_hint(
            format!(
                "untrusted data passed to the generic function `{}` (`{} = {}`)",
                name, param, arg_ty
            ),
            span.clone(),
            hint,
        );
    }

    /// A `@validator` takes untrusted input, returns trusted output, and
    /// says what "valid" means.
    fn check_validator_signature(&mut self, f: &FnDecl) {
        let span = f.span.clone();
        if !f.params.iter().any(|p| crate::untrusted::contains(&p.ty)) {
            self.error_with_hint(
                format!("validator `{}` takes no untrusted input", f.name),
                span.clone(),
                "a @validator checks data a peer sent: give it a parameter of type \
                 `untrusted(T)` (e.g. `msg: untrusted(slice(u8))`), or remove @validator",
            );
        }
        if crate::untrusted::contains(&f.return_type) {
            self.error_with_hint(
                format!(
                    "validator `{}` returns untrusted data (`{}`)",
                    f.name, f.return_type
                ),
                span.clone(),
                "a validator's result is trusted: return the checked value, e.g. \
                 `res(T, E)` or `opt(T)`",
            );
        }
        let refined_return = self
            .current_fn
            .as_ref()
            .is_some_and(|n| self.refined_returns.contains(n));
        if f.ensures.is_empty() && !refined_return {
            self.error_with_hint(
                format!(
                    "validator `{}` does not say what valid means: it has no @ensures",
                    f.name
                ),
                span,
                "a validator's @ensures is the meaning of \"valid\": every return is proven to \
                 meet it or checked there at run time (at V3, proven). E.g. \
                 `@ensures(unwrap_or(result, cast(u32, 0)) < 64)` for a `res(u32, E)`, or \
                 return a refined type (`type TabId = u32 where self < 64;`)",
            );
        }
    }

    // === Error helpers ===

    /// `void` has no values, so it can't be the type of a variable,
    /// parameter, struct field or const (the C would declare an object of
    /// incomplete type).
    fn reject_void_value(&mut self, ty: &TypeExpr, what: &str, span: &Span) {
        if matches!(ty, TypeExpr::Void) {
            self.error_with_hint(
                format!("a {what} cannot have type void"),
                span.clone(),
                "void is only valid as a function return type or behind a pointer (raw(void))",
            );
        }
    }

    /// C can't pass an array by value out of a function, so an array
    /// can't be returned, held by an `opt`/`res` or be a generic type
    /// argument (#153). Rejects such a type anywhere inside `ty`.
    fn reject_array_types(&mut self, ty: &TypeExpr, span: &Span) {
        self.check_type_args(ty, span);
        let is_arr = |t: &TypeExpr| matches!(t, TypeExpr::Arr(..));
        match ty {
            TypeExpr::Opt(t) if is_arr(t) => self.reject_array_payload("held by an `opt`", span),
            TypeExpr::Res(a, b) if is_arr(a) || is_arr(b) => {
                self.reject_array_payload("held by a `res`", span)
            }
            TypeExpr::NamedGeneric(_, args) if args.iter().any(is_arr) => {
                self.reject_array_payload("a type argument", span)
            }
            TypeExpr::Fn { ret, .. } if is_arr(ret) => {
                self.reject_array_payload("a function type's return value", span)
            }
            _ => {}
        }
        match ty {
            TypeExpr::Ref(t)
            | TypeExpr::Mref(t)
            | TypeExpr::Raw(t)
            | TypeExpr::Rawm(t)
            | TypeExpr::Own(t)
            | TypeExpr::Slice(t)
            | TypeExpr::Opt(t)
            | TypeExpr::Arr(t, _) => self.reject_array_types(t, span),
            TypeExpr::Res(a, b) => {
                self.reject_array_types(a, span);
                self.reject_array_types(b, span);
            }
            TypeExpr::NamedGeneric(_, args) => {
                for a in args {
                    self.reject_array_types(a, span);
                }
            }
            TypeExpr::Fn { params, ret, .. } => {
                for p in params {
                    self.reject_array_types(p, span);
                }
                self.reject_array_types(ret, span);
            }
            _ => {}
        }
    }

    fn reject_array_return(&mut self, ret: &TypeExpr, span: &Span) {
        if matches!(ret, TypeExpr::Arr(..)) {
            self.reject_array_payload("returned", span);
        }
        self.reject_array_types(ret, span);
    }

    fn reject_array_payload(&mut self, what: &str, span: &Span) {
        self.error_with_hint(
            format!("an array can't be {what}: C has no way to return or wrap an array by value"),
            span.clone(),
            "wrap the array in a struct (`struct Buf { a: arr(T, N), }`) or pass it by `ref`/`mref`",
        );
    }

    /// Reject a write into an embedded table (RFC 0026): `at(T, i) = v`,
    /// `addrm(at(T, i))`, where `T` is an `embed(...)` constant.
    fn reject_embed_write(&mut self, place: &Expr, span: &Span) -> bool {
        let mut e = place;
        loop {
            match e {
                Expr::At { base, .. } | Expr::Field { base, .. } => e = base,
                Expr::Paren { inner, .. } => e = inner,
                // A local or a `match` binder of the same name shadows the
                // constant: only the constant itself is read-only.
                Expr::Ident { name, .. }
                    if self.embed_consts.contains(name)
                        && self
                            .lookup_path(name)
                            .is_none_or(|s| s.kind == SymbolKind::Constant) =>
                {
                    self.error_with_hint(
                        format!(
                            "`{}` is embedded data: it is read-only",
                            name.replace("__", "::")
                        ),
                        span.clone(),
                        "an embedded table is the file fastc.lock pins; copy the element into \
                         a local to change it",
                    );
                    return true;
                }
                _ => return false,
            }
        }
    }

    /// `const T: slice(E) = embed("name");` (RFC 0026): `E` is a
    /// fixed-width integer or a struct of them, and the file holds a whole
    /// number of elements.
    fn check_embed_const(&mut self, decl: &crate::ast::ConstDecl, e: &crate::ast::EmbedRef) {
        let TypeExpr::Slice(elem) = &decl.ty else {
            self.error_with_hint(
                format!(
                    "const '{}' is `embed(\"{}\")`, so its type must be a slice, not `{}`",
                    decl.name, e.name, decl.ty
                ),
                decl.span.clone(),
                "write `slice(u8)` for bytes, `slice(u32)` for little-endian 32-bit values, \
                 or `slice(S)` for records of a struct of integers",
            );
            return;
        };
        let structs = &self.struct_decls;
        let lookup = |name: &str| {
            structs
                .get(name)
                .filter(|s| s.generics.is_empty())
                .map(|s| s.fields.iter().map(|f| f.ty.clone()).collect())
        };
        let layout = match crate::embed::element_layout(elem, &lookup) {
            Ok(l) => l,
            Err(why) => {
                self.error(
                    format!("const '{}' can't be embedded data: {}", decl.name, why),
                    decl.span.clone(),
                );
                return;
            }
        };
        let size = crate::embed::element_size(&layout);
        if let Some(data) = &e.data
            && data.bytes.len() % size != 0
        {
            self.error_with_hint(
                format!(
                    "embedded data `{}` ({}) is {} bytes, not a whole number of `{}` elements \
                     ({} bytes each)",
                    e.name,
                    data.path,
                    data.bytes.len(),
                    elem,
                    size
                ),
                decl.span.clone(),
                "the file holds the elements one after the other, each field little-endian, \
                 with no padding; regenerate it, or declare the element type it was written \
                 with",
            );
        }
    }

    /// Check a `const` initializer against its declared type. Integer
    /// and float literals adapt to any integer / float type (as long as
    /// the value fits); everything else must match exactly, as in a
    /// `let`.
    fn check_const(&mut self, decl: &crate::ast::ConstDecl) {
        if let ConstExpr::Embed(e) = &decl.value {
            self.check_embed_const(decl, e);
            return;
        }
        self.reject_void_value(&decl.ty, "const", &decl.span);
        self.reject_array_types(&decl.ty, &decl.span);
        if matches!(decl.ty, TypeExpr::Void) {
            return;
        }
        // A value of an enum with payloads (RFC 0011) is built by a
        // constructor function, not a C constant: no `const` or constant
        // table (RFC 0022) holds one.
        let mut elem = &decl.ty;
        while let TypeExpr::Arr(inner, _) = elem {
            elem = inner;
        }
        if self.is_data_enum(elem) {
            self.error_with_hint(
                format!(
                    "a constant can't hold `{}`, an enum with payloads",
                    elem.to_string().replace("__", "::")
                ),
                decl.span.clone(),
                "build the value in a function (`fn default_shape() -> Shape`), or bind it \
                 with `let`",
            );
            return;
        }
        self.check_const_value(&decl.name, &decl.value, &decl.ty, &decl.span);
    }

    /// Check the constant `value` (of const `name`, or an element of its
    /// table) against `ty`.
    fn check_const_value(&mut self, name: &str, value: &ConstExpr, ty: &TypeExpr, span: &Span) {
        if let ConstExpr::Array { elems, count } = value {
            self.check_const_array(name, elems, count.as_deref(), ty, span);
            return;
        }
        if let TypeExpr::Arr(..) = ty {
            // Another table of the same type.
            if let ConstTy::Known(actual) = self.infer_const_expr(value)
                && self.types_compatible(ty, &actual)
            {
                return;
            }
            self.error_with_hint(
                format!(
                    "const '{}' is declared `{}` but its value is not an array",
                    name, ty
                ),
                span.clone(),
                "write the table as an array literal: `[1, 2, 3]`, or `[0; N]`",
            );
            return;
        }
        let ok = match self.infer_const_expr(value) {
            ConstTy::IntLit => self.is_integer(ty),
            ConstTy::FloatLit => is_float(ty),
            ConstTy::Known(actual) => self.types_compatible(ty, &actual),
            // Already reported (unknown name) or not inferable; don't pile on.
            ConstTy::Unknown => true,
        };
        if !ok {
            let actual = match self.infer_const_expr(value) {
                ConstTy::IntLit => "an integer literal".to_string(),
                ConstTy::FloatLit => "a float literal".to_string(),
                ConstTy::Known(t) => format!("{:?}", t),
                ConstTy::Unknown => "an unknown type".to_string(),
            };
            self.error_with_hint(
                format!(
                    "const '{}' is declared {:?} but its value is {}",
                    name, ty, actual
                ),
                span.clone(),
                "change the declared type, or convert the value with cast(T, value)",
            );
            return;
        }
        if let (TypeExpr::Primitive(p), Some(v)) = (ty, const_int_value(value))
            && let Some((min, max)) = int_range(p)
            && (v < min || v > max)
        {
            self.error_with_hint(
                format!(
                    "const '{}' value {} does not fit in {:?} (range {}..={})",
                    name, v, p, min, max
                ),
                span.clone(),
                "use a wider type, or a value within range",
            );
        }
    }

    fn infer_const_expr(&self, expr: &ConstExpr) -> ConstTy {
        match expr {
            ConstExpr::IntLit(_) => ConstTy::IntLit,
            ConstExpr::FloatLit(_) => ConstTy::FloatLit,
            ConstExpr::BoolLit(_) => ConstTy::Known(TypeExpr::Primitive(PrimitiveType::Bool)),
            ConstExpr::CStr(_) => ConstTy::Known(TypeExpr::Raw(Box::new(TypeExpr::Primitive(
                PrimitiveType::U8,
            )))),
            ConstExpr::Bytes(_) => ConstTy::Known(TypeExpr::Slice(Box::new(TypeExpr::Primitive(
                PrimitiveType::U8,
            )))),
            ConstExpr::Ident(name) => match self.symbols.lookup(name) {
                Some(sym) => ConstTy::Known(sym.ty.clone()),
                None => ConstTy::Unknown,
            },
            ConstExpr::Cast { ty, .. } => ConstTy::Known(ty.clone()),
            // Its type is the declaration's (checked by `check_embed_const`).
            ConstExpr::Embed(_) => ConstTy::Unknown,
            ConstExpr::Paren(inner) => self.infer_const_expr(inner),
            // Checked against the declared type by `check_const_array`.
            ConstExpr::Array { .. } => ConstTy::Unknown,
            ConstExpr::Unary { op, operand } => match op {
                UnaryOp::Not => ConstTy::Known(TypeExpr::Primitive(PrimitiveType::Bool)),
                UnaryOp::Neg | UnaryOp::BitNot => self.infer_const_expr(operand),
            },
            ConstExpr::Binary { op, lhs, rhs } => match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => ConstTy::Known(TypeExpr::Primitive(PrimitiveType::Bool)),
                _ => match (self.infer_const_expr(lhs), self.infer_const_expr(rhs)) {
                    (ConstTy::Known(t), _) | (_, ConstTy::Known(t)) => ConstTy::Known(t),
                    (ConstTy::Unknown, _) | (_, ConstTy::Unknown) => ConstTy::Unknown,
                    (ConstTy::IntLit, ConstTy::IntLit) => ConstTy::IntLit,
                    _ => ConstTy::FloatLit,
                },
            },
        }
    }

    fn error(&mut self, message: String, span: Span) {
        self.errors
            .push(CompileError::type_error(message, span, self.source));
    }

    fn error_with_hint(&mut self, message: String, span: Span, hint: impl Into<String>) {
        self.errors.push(CompileError::type_error_with_hint(
            message,
            span,
            self.source,
            hint,
        ));
    }

    fn error_type_mismatch(&mut self, expected: &TypeExpr, actual: &TypeExpr, span: &Span) {
        // Only `untrusted` differs (RFC 0025): say so, and name the
        // validators.
        if (crate::untrusted::contains(actual) || crate::untrusted::contains(expected))
            && self.types_compatible_rec(
                &crate::untrusted::erase(expected),
                &crate::untrusted::erase(actual),
            )
        {
            if crate::untrusted::launders(actual, expected) {
                let message = format!(
                    "untrusted data can't be used where `{}` is expected: this value has type \
                     `{}`, and no validator has checked it",
                    expected, actual
                );
                let hint = crate::untrusted::validate_hint(actual, &self.validators);
                self.error_with_hint(message, span.clone(), hint);
            } else {
                self.error_with_hint(
                    format!(
                        "`{}` can't be used as `{}`: a write through it could store untrusted \
                         data where trusted data is kept",
                        actual, expected
                    ),
                    span.clone(),
                    "only a value without a mutable reference can be treated as untrusted. \
                     Pass a copy of the data (`deref(p)`), or declare the parameter with the \
                     trusted type",
                );
            }
            return;
        }
        let message = format!("type mismatch: expected `{}`, got `{}`", expected, actual);
        match mismatch_hint(expected, actual) {
            Some(hint) => self.error_with_hint(message, span.clone(), hint),
            None => self.error(message, span.clone()),
        }
    }
}

/// The hint for a write to a sealed prelude struct (#208).
fn sealed_hint(owner: &str) -> String {
    match owner {
        "TcpListener" | "TcpConn" => {
            return format!(
                "a `{owner}` is the permission to use one socket that `net::listen_tcp`, \
                 `net::accept` or `net::connect_tcp` opened with a capability; get one only \
                 from those functions (reading `handle` is fine)"
            );
        }
        "CsvReader" => {
            return "`csv::next_record` relies on a reader's position and line fields \
                    describing its text; make one with `csv::reader` and advance it with \
                    `csv::next_record` (reading a field is fine)"
                .to_string();
        }
        _ => {}
    }
    let module = match owner {
        "Vec" => "vec",
        "HashMap" => "hashmap",
        other => other.split("::").next().unwrap_or(other),
    };
    format!(
        "the prelude's `{module}` functions trust `{owner}`'s fields to describe its heap \
         memory, so a write from outside could make them read or write out of bounds; \
         create and change a `{owner}` only through `{module}::` functions (reading a field \
         is fine)"
    )
}

/// Type of a `const` initializer. Bare literals stay flexible so
/// `const MASK: u8 = 255;` doesn't need a cast.
enum ConstTy {
    IntLit,
    FloatLit,
    Known(TypeExpr),
    Unknown,
}

/// Value of a literal-only integer const expression (no names), for
/// range checking. `None` when it isn't one or overflows i128.
fn const_int_value(expr: &ConstExpr) -> Option<i128> {
    match expr {
        ConstExpr::IntLit(n) => Some(*n),
        ConstExpr::Paren(inner) => const_int_value(inner),
        ConstExpr::Unary {
            op: UnaryOp::Neg,
            operand,
        } => const_int_value(operand)?.checked_neg(),
        ConstExpr::Binary { op, lhs, rhs } => {
            let (l, r) = (const_int_value(lhs)?, const_int_value(rhs)?);
            match op {
                BinOp::Add => l.checked_add(r),
                BinOp::Sub => l.checked_sub(r),
                BinOp::Mul => l.checked_mul(r),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Inclusive value range of an integer primitive. `usize`/`isize` use
/// the 64-bit range (the C compiler still diagnoses an out-of-range
/// value on a 32-bit target).
fn int_range(p: &PrimitiveType) -> Option<(i128, i128)> {
    Some(match p {
        PrimitiveType::I8 => (i8::MIN.into(), i8::MAX.into()),
        PrimitiveType::I16 => (i16::MIN.into(), i16::MAX.into()),
        PrimitiveType::I32 => (i32::MIN.into(), i32::MAX.into()),
        PrimitiveType::I64 | PrimitiveType::Isize => (i64::MIN.into(), i64::MAX.into()),
        PrimitiveType::U8 => (0, u8::MAX.into()),
        PrimitiveType::U16 => (0, u16::MAX.into()),
        PrimitiveType::U32 => (0, u32::MAX.into()),
        PrimitiveType::U64 | PrimitiveType::Usize => (0, u64::MAX.into()),
        _ => return None,
    })
}

impl Default for TypeChecker<'_> {
    fn default() -> Self {
        Self::new("", SymbolTable::new())
    }
}

/// `Some("CapFsRead")` when `ty` is a capability or a reference to one.
fn capability_name(ty: &TypeExpr) -> Option<String> {
    match ty {
        TypeExpr::Named(n) if n.starts_with("Cap") && n.len() > 3 => Some(n.clone()),
        TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => capability_name(inner),
        _ => None,
    }
}

/// The `Caps` bundle field holding capability `cap` (`CapFsRead` ->
/// `fs_read`).
fn capability_field(cap: &str) -> String {
    let mut out = String::new();
    for (i, ch) in cap.trim_start_matches("Cap").chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// A short suggestion for the most common type mismatches.
fn mismatch_hint(expected: &TypeExpr, actual: &TypeExpr) -> Option<String> {
    use crate::ast::PrimitiveType as P;
    if let Some(cap) = capability_name(expected) {
        return Some(format!(
            "this argument is a capability. Take `c: ref({})` as a parameter and pass it \
             through; in `main`, use `addr(caps.{})` from `let caps: Caps = caps::init();`",
            cap,
            capability_field(&cap)
        ));
    }
    match (expected, actual) {
        (TypeExpr::Primitive(e), TypeExpr::Primitive(a))
            if e.is_float() && a.is_float() && e.float_bits() == a.float_bits() =>
        {
            Some(format!(
                "`{0}` and `{1}` hold the same bits, but only the IEEE types (`f32ieee`, \
                 `f64ieee`) divide by zero without trapping (RFC 0020); convert explicitly \
                 with `cast({0}, <expr>)`, which costs nothing",
                e, a
            ))
        }
        (TypeExpr::Primitive(e), TypeExpr::Primitive(a)) if *e != P::Bool && *a != P::Bool => {
            Some(format!(
                "fastC never converts values implicitly; write `cast({0}, <expr>)` (a \
                 literal such as `1` takes the type `{0}` from its context by itself)",
                e
            ))
        }
        (TypeExpr::Primitive(P::Bool), TypeExpr::Primitive(_)) => Some(
            "integers do not convert to `bool`; compare explicitly, e.g. `(x != 0)`".to_string(),
        ),
        // A value where a reference is expected: lend it.
        (TypeExpr::Ref(inner), a) if **inner == *a => Some(
            "pass a reference to the value: `addr(x)` (read-only); a parameter that is \
             already a `ref` or `mref` is passed as it is"
                .to_string(),
        ),
        (TypeExpr::Mref(inner), a) if **inner == *a => Some(
            "pass a mutable reference to the local: `addrm(x)`; a parameter that is already \
             an `mref` is passed as it is"
                .to_string(),
        ),
        _ => None,
    }
}

/// Extract the type-name string used to look up methods. Recognizes named
/// types and built-in primitives; strips one level of ref/mref.
pub(crate) fn type_name_of(ty: &TypeExpr) -> Option<String> {
    match ty {
        TypeExpr::Named(n) => Some(n.clone()),
        TypeExpr::Primitive(p) => Some(p.name().to_string()),
        TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => type_name_of(inner),
        _ => None,
    }
}

/// Walk a (formal, actual) type pair and record any type parameter bindings.
/// Used during generic call typecheck to infer `T = <concrete>` from the
/// shape of the actual argument.
///
/// Recurses into compound types so `slice(T)` against `slice(i32)` binds
/// `T -> i32`. Conflicting bindings silently take the first one; the
/// subsequent `types_compatible` check surfaces the mismatch as a regular
/// type error.
pub(crate) fn unify_generic(
    formal: &TypeExpr,
    actual: &TypeExpr,
    type_params: &[String],
    subst: &mut HashMap<String, TypeExpr>,
) {
    match (formal, actual) {
        // Type parameter at the leaf: record the binding.
        (TypeExpr::Named(name), concrete) if type_params.iter().any(|p| p == name) => {
            subst
                .entry(name.clone())
                .or_insert_with(|| concrete.clone());
        }
        // Recurse into matching compound shapes.
        (TypeExpr::Ref(f), TypeExpr::Ref(a))
        | (TypeExpr::Ref(f), TypeExpr::Mref(a))
        | (TypeExpr::Mref(f), TypeExpr::Mref(a))
        | (TypeExpr::Raw(f), TypeExpr::Raw(a))
        | (TypeExpr::Rawm(f), TypeExpr::Rawm(a))
        | (TypeExpr::Own(f), TypeExpr::Own(a))
        | (TypeExpr::Slice(f), TypeExpr::Slice(a))
        | (TypeExpr::Opt(f), TypeExpr::Opt(a)) => unify_generic(f, a, type_params, subst),
        (TypeExpr::Res(ft, fe), TypeExpr::Res(at, ae)) => {
            unify_generic(ft, at, type_params, subst);
            unify_generic(fe, ae, type_params, subst);
        }
        // `untrusted(T)` against `untrusted(u8)` (or a trusted `u8`, which
        // may be passed as untrusted) binds `T -> u8` (RFC 0025).
        (TypeExpr::Untrusted(f), a) => {
            let a = crate::untrusted::payload(a).unwrap_or_else(|| a.clone());
            unify_generic(f, &a, type_params, subst);
        }
        (f, a)
            if crate::untrusted::is_untrusted(a)
                && matches!(crate::untrusted::norm(f), TypeExpr::Untrusted(_)) =>
        {
            if let (Some(f), Some(a)) = (crate::untrusted::payload(f), crate::untrusted::payload(a))
            {
                unify_generic(&f, &a, type_params, subst);
            }
        }
        // Recurse into generic type arguments so `Vec[T]` against
        // `Vec[i32]` binds `T -> i32`. Names must match; the arity check
        // protects against `Pair[T, U]` unifying with `Vec[i32]`.
        (TypeExpr::NamedGeneric(fn_, fargs), TypeExpr::NamedGeneric(an, aargs))
            if fn_ == an && fargs.len() == aargs.len() =>
        {
            for (f, a) in fargs.iter().zip(aargs.iter()) {
                unify_generic(f, a, type_params, subst);
            }
        }
        // Recurse into function pointer types so `fn(T) -> U` against
        // `fn(i32) -> bool` binds `T -> i32, U -> bool`. Needed for
        // higher-order generics like `vec::map[T, U]`.
        (
            TypeExpr::Fn {
                params: fparams,
                ret: fret,
                ..
            },
            TypeExpr::Fn {
                params: aparams,
                ret: aret,
                ..
            },
        ) if fparams.len() == aparams.len() => {
            for (f, a) in fparams.iter().zip(aparams.iter()) {
                unify_generic(f, a, type_params, subst);
            }
            unify_generic(fret, aret, type_params, subst);
        }
        // No deeper structure to bind through; non-matching shapes will be
        // caught by the substituted compatibility check at the call site.
        _ => {}
    }
}

/// Replace every `Named(T)` whose name is in `subst` with the bound type.
/// Used to produce the concrete return type at a generic call site.
pub(crate) fn substitute(ty: &TypeExpr, subst: &HashMap<String, TypeExpr>) -> TypeExpr {
    match ty {
        TypeExpr::Named(name) => subst
            .get(name)
            .cloned()
            .unwrap_or(TypeExpr::Named(name.clone())),
        TypeExpr::NamedGeneric(name, args) => TypeExpr::NamedGeneric(
            name.clone(),
            args.iter().map(|a| substitute(a, subst)).collect(),
        ),
        TypeExpr::Ref(inner) => TypeExpr::Ref(Box::new(substitute(inner, subst))),
        TypeExpr::Mref(inner) => TypeExpr::Mref(Box::new(substitute(inner, subst))),
        TypeExpr::Raw(inner) => TypeExpr::Raw(Box::new(substitute(inner, subst))),
        TypeExpr::Rawm(inner) => TypeExpr::Rawm(Box::new(substitute(inner, subst))),
        TypeExpr::Own(inner) => TypeExpr::Own(Box::new(substitute(inner, subst))),
        TypeExpr::Untrusted(inner) => crate::untrusted::wrap(substitute(inner, subst)),
        TypeExpr::Slice(inner) => TypeExpr::Slice(Box::new(substitute(inner, subst))),
        TypeExpr::Arr(inner, n) => TypeExpr::Arr(Box::new(substitute(inner, subst)), n.clone()),
        TypeExpr::Opt(inner) => TypeExpr::Opt(Box::new(substitute(inner, subst))),
        TypeExpr::Res(t, e) => TypeExpr::Res(
            Box::new(substitute(t, subst)),
            Box::new(substitute(e, subst)),
        ),
        TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => TypeExpr::Fn {
            is_unsafe: *is_unsafe,
            params: params.iter().map(|p| substitute(p, subst)).collect(),
            ret: Box::new(substitute(ret, subst)),
        },
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => ty.clone(),
    }
}

/// Every field type of the struct `decl` at the type arguments `args`
/// (none for a non-generic struct), in declaration order. The walkers
/// that ask what a struct value holds (ownership, references, writable
/// references, views, `untrusted`) read fields through this, so a generic
/// struct's `T` is what the instantiation says (`Box[Str]` holds a
/// `Str`), never the parameter's bare name (#422). The struct twin of
/// [`payload_types`].
pub(crate) fn field_types(decl: &StructDecl, args: &[TypeExpr]) -> Vec<TypeExpr> {
    if decl.generics.is_empty() || crate::fault::active("struct-instance-fields-unsubstituted") {
        return decl.fields.iter().map(|f| f.ty.clone()).collect();
    }
    let subst: HashMap<String, TypeExpr> = decl
        .generics
        .iter()
        .zip(args)
        .map(|(p, a)| (p.name.clone(), a.clone()))
        .collect();
    decl.fields
        .iter()
        .map(|f| substitute(&f.ty, &subst))
        .collect()
}

/// `type_params[i] -> type_args[i]`.
fn build_type_subst(type_params: &[String], type_args: &[TypeExpr]) -> HashMap<String, TypeExpr> {
    type_params
        .iter()
        .cloned()
        .zip(type_args.iter().cloned())
        .collect()
}

/// Is `ty` one of the float types (`f32`, `f64`, `f32ieee`, `f64ieee`)?
pub(crate) fn is_float(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Primitive(p) if p.is_float())
}

/// The unsigned integer type with the bits of the float type `p` (`u64`
/// for `f64` / `f64ieee`, `u32` for `f32` / `f32ieee`), for `bit_cast`
/// (RFC 0020).
pub(crate) fn float_bits_type(p: PrimitiveType) -> Option<PrimitiveType> {
    match p.float_bits()? {
        32 => Some(PrimitiveType::U32),
        _ => Some(PrimitiveType::U64),
    }
}

#[cfg(test)]
mod tests {
    use crate::driver::compile;

    fn check_error(source: &str, expected_substr: &str) {
        let result = compile(source, "test.fc");
        assert!(result.is_err(), "Expected error for: {}", source);
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(
            err_msg.contains(expected_substr),
            "Expected error containing '{}', got: {}",
            expected_substr,
            err_msg
        );
    }

    fn check_ok(source: &str) {
        let result = compile(source, "test.fc");
        assert!(
            result.is_ok(),
            "Expected success for: {}\nGot error: {:?}",
            source,
            result.err()
        );
    }

    // === Types with no C lowering ===

    #[test]
    fn test_void_payload_types_rejected() {
        check_error(
            "fn f(x: opt(void)) -> i32 { return 0; }",
            "opt(void) is not a valid type",
        );
        check_error(
            "enum E { A, } fn f(x: res(void, E)) -> i32 { return 0; }",
            "res(void, E) is not a valid type",
        );
        check_error(
            "fn f(x: res(i32, void)) -> i32 { return 0; }",
            "res(T, void) is not a valid type",
        );
        check_error(
            "fn f(x: slice(void)) -> i32 { return 0; }",
            "slice(void) is not a valid type",
        );
    }

    #[test]
    fn test_void_values_rejected() {
        check_error(
            "fn f(v: void) -> i32 { return 0; }",
            "a parameter cannot have type void",
        );
        check_error(
            "struct S { v: void, } fn main() -> i32 { return 0; }",
            "a struct field cannot have type void",
        );
        check_error(
            "fn g() -> void { return; } fn f() -> i32 { let v: void = g(); return 0; }",
            "a variable cannot have type void",
        );
    }

    #[test]
    fn test_arrays_by_value_out_of_a_function_rejected() {
        check_error(
            "fn f(a: arr(i32, 2)) -> arr(i32, 2) { return a; }",
            "an array can't be returned",
        );
        check_error(
            "fn f(x: opt(arr(i32, 2))) -> i32 { return 0; }",
            "an array can't be held by an `opt`",
        );
        check_error(
            "enum E { A, } fn f(x: ref(res(arr(i32, 2), E))) -> i32 { return 0; }",
            "an array can't be held by a `res`",
        );
        check_error(
            "struct B[T] { w: T, } fn f(x: B[arr(u8, 2)]) -> i32 { return 0; }",
            "an array can't be a type argument",
        );
        check_error(
            "fn f(g: fn() -> arr(u8, 2)) -> i32 { return 0; }",
            "an array can't be a function type's return value",
        );
        check_error(
            "struct S { a: arr(u8, 2), } fn f(s: S) -> i32 { discard(ok(s.a)); return 0; }",
            "an array can't be held by a `res`",
        );
        check_ok(
            "fn f(a: ref(arr(i32, 2)), b: arr(arr(u8, 2), 3), s: slice(arr(i32, 2))) -> i32 { return 0; } \
             fn main() -> i32 { return 0; }",
        );
    }

    #[test]
    fn test_struct_literal_fields_are_checked() {
        check_error(
            "struct P { x: i64, } fn main() -> i32 { let v: i32 = 1; let p: P = P { x: v }; return 0; }",
            "type mismatch: expected `i64`, got `i32`",
        );
        check_error(
            "struct P { x: i64, } fn main() -> i32 { let p: P = P { y: cast(i64, 1) }; return 0; }",
            "struct `P` has no field `y`",
        );
        check_error(
            "struct B[T] { w: T, n: i32, } \
             fn main() -> i32 { let b: B[u8] = B { w: cast(u8, 1), n: true }; return 0; }",
            "type mismatch: expected `i32`, got `bool`",
        );
        // A generic literal's field is typed from the expected type.
        check_ok(
            "enum E { A, } struct B[T] { w: T, } \
             fn f() -> B[res(i64, E)] { return B { w: err(E_A) }; } \
             fn main() -> i32 { let b: B[opt(u8)] = B { w: none(u8) }; return 0; }",
        );
    }

    // === Const initializers ===

    #[test]
    fn test_const_initializer_must_match_type() {
        check_error("const B: i32 = true;", "const 'B' is declared");
        check_error("const S: i32 = cstr(\"x\");", "const 'S' is declared");
        check_error("const F: i32 = 1.5;", "const 'F' is declared");
        check_ok("const M: u8 = 255; const N: i64 = (cast(i64, M) * 2); const Z: f32 = 1.5;");
        check_error(
            "const M: u8 = 255; const N: i64 = (M * 2);",
            "const 'N' is declared",
        );
        check_ok("const A: i32 = 2; const B: i32 = (A * 3); const S: raw(u8) = cstr(\"x\");");
    }

    #[test]
    fn test_const_literal_must_fit_type() {
        check_error("const B: u8 = 300;", "does not fit in U8");
        check_error("const N: u32 = -1;", "does not fit in U32");
        check_error("const I: i8 = (100 + 28);", "does not fit in I8");
        check_ok("const I: i8 = -128; const U: u64 = 18446744073709551615;");
    }

    // === Type mismatch tests ===

    #[test]
    fn test_type_mismatch_let() {
        check_error("fn foo() -> void { let x: i32 = true; }", "type mismatch");
    }

    #[test]
    fn test_type_mismatch_return() {
        check_error("fn foo() -> i32 { return true; }", "type mismatch");
    }

    #[test]
    fn test_type_mismatch_binary() {
        check_error("fn foo() -> i32 { return (1 + true); }", "type mismatch");
    }

    #[test]
    fn test_type_mismatch_assignment() {
        check_error(
            "fn foo() -> void { let x: i32 = 1; x = true; }",
            "type mismatch",
        );
    }

    // === Operator type tests ===

    #[test]
    fn test_logical_requires_bool() {
        check_error(
            "fn foo() -> bool { return (1 && 2); }",
            "logical operator requires bool",
        );
    }

    #[test]
    fn test_not_requires_bool() {
        check_error(
            "fn foo() -> bool { return !1; }",
            "logical not requires bool",
        );
    }

    #[test]
    fn test_condition_requires_bool() {
        check_error("fn foo() -> void { if (1) { } }", "condition must be bool");
    }

    #[test]
    fn test_while_condition_requires_bool() {
        check_error(
            "fn foo() -> void { while (1) { } }",
            "condition must be bool",
        );
    }

    // === Unsafe context tests ===

    #[test]
    fn test_unsafe_function_call_requires_unsafe() {
        check_error(
            "unsafe fn danger() -> i32 { return 1; } fn foo() -> i32 { return danger(); }",
            "call to unsafe function requires unsafe block",
        );
    }

    #[test]
    fn test_unsafe_function_call_in_unsafe_block() {
        check_ok(
            "unsafe fn danger() -> i32 { return 1; } fn foo() -> i32 { unsafe { return danger(); } }",
        );
    }

    #[test]
    fn test_unsafe_function_can_call_unsafe() {
        check_ok(
            "unsafe fn danger() -> i32 { return 1; } unsafe fn foo() -> i32 { return danger(); }",
        );
    }

    // === Function call tests ===

    #[test]
    fn test_wrong_argument_count() {
        check_error(
            "fn bar(x: i32, y: i32) -> i32 { return (x + y); } fn foo() -> i32 { return bar(1); }",
            "'bar' takes 2 arguments but 1 was given",
        );
    }

    #[test]
    fn test_wrong_argument_type() {
        check_error(
            "fn bar(x: i32) -> i32 { return x; } fn foo() -> i32 { return bar(true); }",
            "type mismatch",
        );
    }

    #[test]
    fn test_call_non_function() {
        // When calling a non-function, the type checker reports "cannot call non-function type"
        // but the return type mismatch may also be reported
        check_error(
            "fn foo() -> i32 { let x: i32 = 1; return x(); }",
            "cannot call non-function",
        );
    }

    // === Return type tests ===

    #[test]
    fn test_missing_return_value() {
        check_error("fn foo() -> i32 { return; }", "expected return value");
    }

    #[test]
    fn test_void_function_ok() {
        check_ok("fn foo() -> void { return; }");
    }

    #[test]
    fn test_void_function_implicit_return() {
        check_ok("fn foo() -> void { let x: i32 = 1; }");
    }

    // === Valid programs ===

    #[test]
    fn test_basic_arithmetic() {
        check_ok("fn foo() -> i32 { return (1 + 2); }");
    }

    #[test]
    fn test_comparison() {
        check_ok("fn foo() -> bool { return (1 < 2); }");
    }

    #[test]
    fn test_logical_ops() {
        check_ok("fn foo() -> bool { return (true && false); }");
    }

    #[test]
    fn test_function_call() {
        check_ok("fn bar(x: i32) -> i32 { return x; } fn foo() -> i32 { return bar(1); }");
    }

    #[test]
    fn test_nested_calls() {
        check_ok(
            "fn a(x: i32) -> i32 { return x; } fn b(x: i32) -> i32 { return a(x); } fn foo() -> i32 { return b(1); }",
        );
    }

    // === Generic fn tests (stage 0.9) ===

    #[test]
    fn test_generic_identity_inferred() {
        check_ok(
            "fn id[T](x: T) -> T { return x; } \
             fn main() -> i32 { return id(7); }",
        );
    }

    #[test]
    fn test_generic_two_instantiations() {
        check_ok(
            "fn id[T](x: T) -> T { return x; } \
             fn main() -> i32 { let a: i32 = id(1); let b: bool = id(true); return a; }",
        );
    }

    #[test]
    fn test_generic_two_params() {
        check_ok(
            "fn pick[A, B](a: A, b: B) -> A { return a; } \
             fn main() -> i32 { return pick(5, true); }",
        );
    }

    #[test]
    fn test_generic_return_type_mismatch_errors() {
        // `id(42)` infers T=i32 but the let binding expects bool.
        check_error(
            "fn id[T](x: T) -> T { return x; } \
             fn main() -> i32 { let b: bool = id(42); return 0; }",
            "type mismatch",
        );
    }

    // === Method-call tests (stage 1.0) ===

    #[test]
    fn test_method_call_ok() {
        check_ok(
            "struct P { x: i32, y: i32 } \
             impl P { fn x_value(self: ref(Self)) -> i32 { return 0; } } \
             fn main() -> i32 { let p: P = P { x: 1, y: 2 }; return p.x_value(); }",
        );
    }

    #[test]
    fn test_method_call_with_extra_args() {
        check_ok(
            "struct P { x: i32, y: i32 } \
             impl P { fn add(self: ref(Self), dx: i32) -> i32 { return dx; } } \
             fn main() -> i32 { let p: P = P { x: 1, y: 2 }; return p.add(7); }",
        );
    }

    #[test]
    fn test_unknown_method_errors() {
        check_error(
            "struct P { x: i32, y: i32 } \
             fn main() -> i32 { let p: P = P { x: 1, y: 2 }; return p.nope(); }",
            "no method 'nope'",
        );
    }

    #[test]
    fn test_method_arg_type_mismatch_errors() {
        check_error(
            "struct P { x: i32, y: i32 } \
             impl P { fn add(self: ref(Self), dx: i32) -> i32 { return dx; } } \
             fn main() -> i32 { let p: P = P { x: 1, y: 2 }; return p.add(true); }",
            "type mismatch",
        );
    }

    // === Trait + bounded generic tests (stage 1.0 slice 2) ===

    #[test]
    fn test_trait_bounded_call_ok() {
        check_ok(
            "trait Greeter { fn greet(self: ref(Self)) -> i32; } \
             struct P { x: i32, y: i32 } \
             impl Greeter for P { fn greet(self: ref(Self)) -> i32 { return 7; } } \
             fn shout[T: Greeter](x: T) -> i32 { return x.greet(); } \
             fn main() -> i32 { let p: P = P { x: 0, y: 0 }; return shout(p); }",
        );
    }

    #[test]
    fn test_trait_unsatisfied_bound_errors() {
        check_error(
            "trait Greeter { fn greet(self: ref(Self)) -> i32; } \
             struct P { x: i32, y: i32 } \
             struct Q { v: i32 } \
             impl Greeter for P { fn greet(self: ref(Self)) -> i32 { return 7; } } \
             fn shout[T: Greeter](x: T) -> i32 { return 0; } \
             fn main() -> i32 { let q: Q = Q { v: 1 }; return shout(q); }",
            "does not implement trait",
        );
    }

    #[test]
    fn test_trait_method_on_bounded_type_param_unknown() {
        // Calling a method that the bounded trait does not declare.
        check_error(
            "trait Greeter { fn greet(self: ref(Self)) -> i32; } \
             struct P { x: i32, y: i32 } \
             impl Greeter for P { fn greet(self: ref(Self)) -> i32 { return 7; } } \
             fn shout[T: Greeter](x: T) -> i32 { return x.nope(); } \
             fn main() -> i32 { let p: P = P { x: 0, y: 0 }; return shout(p); }",
            "no method 'nope'",
        );
    }

    // === Built-in trait tests (stage 1.0 slice 3) ===

    #[test]
    fn test_builtin_ord_on_i32() {
        check_ok(
            "fn max[T: Ord](a: T, b: T) -> T { \
                if (a.less_than(addr(b))) { return b; } \
                return a; \
             } \
             fn main() -> i32 { return max(7, 35); }",
        );
    }

    #[test]
    fn test_builtin_ord_on_f64() {
        check_ok(
            "fn max[T: Ord](a: T, b: T) -> T { \
                if (a.less_than(addr(b))) { return b; } \
                return a; \
             } \
             fn main() -> i32 { let f: f64 = max(1.5, 2.5); return 0; }",
        );
    }

    #[test]
    fn test_builtin_ord_on_bool_errors() {
        // `bool` deliberately does not implement Ord — only Eq + Copy.
        check_error(
            "fn max[T: Ord](a: T, b: T) -> T { return a; } \
             fn main() -> i32 { let x: bool = max(true, false); return 0; }",
            "does not implement trait 'Ord'",
        );
    }

    // === Drop trait tests (stage 1.0 slice 4) ===

    #[test]
    fn test_drop_impl_ok() {
        check_ok(
            "struct R { v: i32 } \
             impl Drop for R { fn drop(self: mref(Self)) -> void {} } \
             fn main() -> i32 { let r: R = R { v: 1 }; return 0; }",
        );
    }

    #[test]
    fn test_drop_without_impl_no_op() {
        // A struct without `impl Drop` simply has no drop call inserted —
        // it still typechecks fine.
        check_ok(
            "struct R { v: i32 } \
             fn main() -> i32 { let r: R = R { v: 1 }; return 0; }",
        );
    }

    // === Stdlib math module tests (stage 1.1 slice 1) ===

    #[test]
    fn test_math_min_max_i32() {
        check_ok(
            "use math::min; use math::max; \
             fn main() -> i32 { return (min(7, 35) + max(7, 35)); }",
        );
    }

    #[test]
    fn test_math_clamp_f64() {
        // Bounded-generic clamp works on any Ord-implementing primitive.
        check_ok(
            "use math::clamp; \
             fn main() -> i32 { let x: f64 = clamp(50.0, 1.0, 35.0); return 0; }",
        );
    }

    #[test]
    fn test_math_abs_i32() {
        check_ok(
            "use math::abs_i32; \
             fn main() -> i32 { return abs_i32(0 - 100); }",
        );
    }

    // === Doc comment tests (stage 1.1 slice 2) ===

    #[test]
    fn test_doc_comments_on_fn() {
        check_ok(
            "/// First line.\n\
             /// Second line.\n\
             fn add(a: i32, b: i32) -> i32 { return (a + b); }\n\
             fn main() -> i32 { return add(1, 2); }",
        );
    }

    #[test]
    fn test_doc_comments_on_struct() {
        check_ok(
            "/// Point doc.\n\
             struct P { x: i32, y: i32 }\n\
             fn main() -> i32 { let p: P = P { x: 1, y: 2 }; return 0; }",
        );
    }

    #[test]
    fn test_regular_comments_still_stripped() {
        // `//` (single-slash) comments must not appear as doc comments — they
        // continue to be stripped by `strip_comments` before parsing.
        check_ok(
            "// regular comment\n\
             fn main() -> i32 { return 0; }",
        );
    }

    // === Function-pointer tests (stage 1.1 slice 5) ===

    #[test]
    fn test_fn_ptr_pass_and_call() {
        check_ok(
            "fn dbl(x: i32) -> i32 { return (x * 2); } \
             fn apply(f: fn(i32) -> i32, x: i32) -> i32 { return f(x); } \
             fn main() -> i32 { return apply(dbl, 5); }",
        );
    }

    #[test]
    fn test_fn_ptr_local_binding() {
        check_ok(
            "fn add_one(x: i32) -> i32 { return (x + 1); } \
             fn main() -> i32 { \
                let f: fn(i32) -> i32 = add_one; \
                return f(41); \
             }",
        );
    }

    // === Generic struct tests (stage 1.1 slice 6) ===

    #[test]
    fn test_generic_struct_decl_and_use() {
        check_ok(
            "struct Pair[A, B] { first: A, second: B } \
             fn main() -> i32 { \
                let p: Pair[i32, bool] = Pair { first: 7, second: true }; \
                return p.first; \
             }",
        );
    }

    #[test]
    fn test_generic_struct_multiple_instantiations() {
        check_ok(
            "struct Pair[A, B] { first: A, second: B } \
             fn main() -> i32 { \
                let a: Pair[i32, bool] = Pair { first: 1, second: true }; \
                let b: Pair[f64, i32] = Pair { first: 1.5, second: 2 }; \
                return (a.first + b.second); \
             }",
        );
    }

    // === Contract clauses (#19) ===

    #[test]
    fn contract_int_plus_bool_is_a_type_error() {
        check_error(
            "@requires(x + true)\nfn f(x: i32) -> i32 { return x; }",
            "type error in @requires: `+` needs two operands of the same numeric type, got i32 and bool",
        );
    }

    #[test]
    fn contract_must_be_bool() {
        check_error(
            "@ensures(result + 1)\nfn f(x: i32) -> i32 { return x; }",
            "the clause must be a bool condition, got i32",
        );
    }

    /// Names in a clause are checked by the resolver (`resolve_contracts`),
    /// once, before typechecking: these errors come from resolve.
    #[test]
    fn contract_unknown_names_are_reported() {
        check_error(
            "@requires(y > 0)\nfn f(x: i32) -> i32 { return x; }",
            "unknown name 'y' in @requires",
        );
        check_error(
            "@requires(result > 0)\nfn f(x: i32) -> i32 { return x; }",
            "`result` is only available in @ensures",
        );
        check_error(
            "@ensures(result > 0)\nfn f(x: i32) -> void { return; }",
            "the function returns void",
        );
    }

    #[test]
    fn contract_literals_take_the_operand_type() {
        check_ok(
            "@requires(balance >= 0)\n@ensures(result >= 0)\n\
             fn f(balance: i64) -> i64 { return balance; }",
        );
        check_ok("@requires(n > 0)\nfn g(n: usize) -> usize { return n; }");
        check_ok("@requires((x + 1) > 0)\nfn h(x: u8) -> u8 { return x; }");
    }

    #[test]
    fn contract_literals_must_fit() {
        check_error(
            "@requires(x < 300)\nfn f(x: u8) -> u8 { return x; }",
            "integer literal 300 does not fit u8",
        );
        check_error(
            "@requires(n > -1)\nfn f(n: u32) -> u32 { return n; }",
            "integer literal -1 does not fit u32",
        );
    }

    #[test]
    fn contract_left_literal_in_arithmetic_is_i32() {
        check_error(
            "@ensures((0 - result) <= 0)\nfn f(x: i64) -> i64 { return x; }",
            "an integer literal on the left of `-` is i32",
        );
        check_ok("@ensures((0 - result) <= 0)\nfn f(x: i32) -> i32 { return x; }");
    }

    #[test]
    fn contract_mixed_operand_types_are_rejected() {
        check_error(
            "@requires(a < b)\nfn f(a: u32, b: i32) -> i32 { return b; }",
            "`<` compares u32 with i32",
        );
        check_error(
            "@requires(a && (b > 0))\nfn f(a: i32, b: i32) -> i32 { return b; }",
            "`&&` needs bool operands, got i32",
        );
    }

    #[test]
    fn type_table_records_body_and_contract_types() {
        use crate::ast::{Expr, Item, PrimitiveType, Stmt, TypeExpr};
        let src = "@requires(n >= 0)\nfn f(n: i64) -> i64 { let y: i64 = n; return y; }";
        let file = crate::parse(src, "t.fc").unwrap();
        let mut resolver = crate::resolve::Resolver::new(src);
        resolver.resolve(&file).unwrap();
        let mut tc = super::TypeChecker::new(src, resolver.into_symbols());
        tc.check(&file).unwrap();
        let table = tc.take_types();
        let types = table.function("f").expect("f has a table");
        let Item::Fn(f) = &file.items[0] else {
            panic!()
        };
        let i64_ = TypeExpr::Primitive(PrimitiveType::I64);
        let Expr::Binary { rhs, .. } = &f.requires[0] else {
            panic!()
        };
        assert_eq!(types.get(rhs), Some(&i64_), "the literal 0 is i64 here");
        assert_eq!(
            types.get(&f.requires[0]),
            Some(&TypeExpr::Primitive(PrimitiveType::Bool))
        );
        let Stmt::Return { value: Some(v), .. } = &f.body.stmts[1] else {
            panic!()
        };
        assert_eq!(types.get(v), Some(&i64_));
    }
}
