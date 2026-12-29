//! Name resolution pass
//!
//! This pass walks the AST and:
//! 1. Builds a symbol table with all definitions
//! 2. Resolves all name references to their declarations
//! 3. Reports undefined name errors

mod qualify;
mod scope;

pub use qualify::Qualifications;
pub use scope::*;

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Block, ConstExpr, Expr, ExternBlock, ExternItem, File, FnDecl, Item, Stmt, StructDecl,
    TypeExpr, UseDecl, UseItems,
};
use crate::diag::CompileError;
use crate::lexer::Span;

/// Name resolver
pub struct Resolver<'a> {
    symbols: SymbolTable,
    source: &'a str,
    errors: Vec<CompileError>,
    /// H6: name of the function currently being resolved. Synthetic
    /// closure-lifted functions are named `__lambda_<N>`. When the
    /// resolver hits an undefined name inside one of those, the
    /// diagnostic gets the closure-captures explanation instead of
    /// the generic "did you mean ...?".
    current_fn_name: Option<String>,
    /// `(module path, member name)` for functions and enum variants inside a module,
    /// prelude included. Used to suggest `use io::println;` when a
    /// bare `println` is undefined.
    module_members: Vec<(String, String)>,
    /// The enum each variant in `module_members` belongs to, keyed by
    /// `(module path, variant name)`: an undefined `E_V` suggests
    /// `use m::E;`, which imports the variants too (since 1.6).
    module_variant_enums: HashMap<(String, String), String>,
    /// Path of the module being declared or resolved (empty at the root).
    module_path: Vec<String>,
    /// Declaring the items of an `extern "C"` block, whose names are C's
    /// own and are never module-qualified.
    in_extern: bool,
    /// Canonical path (`str::byte_at`, or the bare name for a root
    /// item) of each module-level item, keyed by the scope it is
    /// visible in and its name there. `use` imports copy the entry of
    /// the item they import.
    canonical: HashMap<(usize, String), String>,
    /// Names a glob import brought into a scope. An item declared in
    /// the scope, or an explicit `use`, takes precedence over these.
    glob_imported: HashSet<(usize, String)>,
    /// Names two glob imports brought into the same scope from
    /// different items. Using one is an error (`(first, second)` path).
    ambiguous: HashMap<(usize, String), (String, String)>,
    /// The resolver's decision for every reference to a module item,
    /// applied to the AST by [`Qualifications::apply`].
    qualifications: Qualifications,
    /// Resolving a contract clause: an undefined name is reported as
    /// unknown in that clause, with the contract's own hint.
    in_contract: Option<ContractKind>,
    /// Locals the `@assert` fix-it has named so far (`got`, `got2`, ...),
    /// so two fix-its never pick the same name.
    hoisted: usize,
    /// The last segment of every `@purity(pure)` function's name (`pred`s
    /// included): a call to one may be legal in an `@assert` (RFC 0023),
    /// so the fix-it leaves it alone.
    pure_fns: HashSet<String>,
    /// `(scope, name, from scope)` for every symbol a `use` copied into
    /// a scope, in import order.
    imports: Vec<(usize, String, usize)>,
    /// The variant names (`E_V`) of every enum, keyed by a scope it is
    /// visible in (where it is declared, or imported to) and its name
    /// there: `use m::E;` brings them along (RFC 0011, since 1.6).
    enum_variants: HashMap<(usize, String), Vec<String>>,
    /// Canonical path of every function declared without `pub` inside
    /// a module, with the path of that module. Such a function is
    /// visible only inside that module and the modules nested in it
    /// (#45).
    private_fns: HashMap<String, Vec<String>>,
    /// Function keys shared by verification and C emission, before imports.
    function_paths: HashMap<String, String>,
    /// Every function of an `extern` block inside a module, by the scope
    /// it is declared in and its name, with the path of that module.
    /// Extern items have no `pub`: they are private to the module like a
    /// non-`pub` fn (#177). Keyed by scope, not canonical path, because
    /// an extern function's canonical path is its C name.
    private_externs: HashMap<(usize, String), Vec<String>>,
}

/// Which contract clause (or other specification expression) an
/// expression belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContractKind {
    Requires,
    Ensures,
    /// The `where` predicate of a refined type alias (#22).
    Refinement,
    /// `@assert(...)` (#23).
    Assert,
    /// `@invariant(...)` on a loop (#23).
    Invariant,
    /// The initializer of a `ghost let` (#23).
    Ghost,
    /// A `@decreases(...)` measure, on a loop or a function (#294).
    Decreases,
    /// The expression of a named predicate, `pred name(args) = e;`
    /// (RFC 0023).
    Pred,
}

impl ContractKind {
    fn annotation(self) -> &'static str {
        match self {
            ContractKind::Requires => "@requires",
            ContractKind::Ensures => "@ensures",
            ContractKind::Refinement => "a refinement predicate",
            ContractKind::Assert => "@assert",
            ContractKind::Invariant => "@invariant",
            ContractKind::Ghost => "a ghost initializer",
            ContractKind::Decreases => "@decreases",
            ContractKind::Pred => "a predicate",
        }
    }

    /// May the expression call a function (RFC 0023)? Only one the
    /// annotation check accepts as pure and terminating
    /// (`crate::annotation_check`).
    fn allows_calls(self) -> bool {
        matches!(
            self,
            ContractKind::Requires
                | ContractKind::Ensures
                | ContractKind::Assert
                | ContractKind::Invariant
                | ContractKind::Pred
        )
    }

    /// What the expression may refer to, for diagnostics.
    fn scope_hint(self) -> &'static str {
        match self {
            ContractKind::Requires | ContractKind::Ensures => {
                "a contract can use the function's parameters, constants and, \
                 in @ensures, `result`"
            }
            ContractKind::Refinement => "a refinement predicate can use `self` and constants",
            ContractKind::Assert | ContractKind::Invariant | ContractKind::Ghost => {
                "it can use the parameters, locals and ghost variables in scope, and constants"
            }
            ContractKind::Decreases => {
                "a loop's measure can use the parameters, locals and ghost variables in \
                 scope, and constants; a function's, its parameters and constants"
            }
            ContractKind::Pred => {
                "a predicate can use its parameters, constants and calls to pure functions"
            }
        }
    }
}

/// The last segment of the name of every `@purity(pure)` function in
/// `items` (modules included; `pred`s are pure).
fn collect_pure_fns(items: &[Item], out: &mut HashSet<String>) {
    for item in items {
        match item {
            Item::Fn(f) if matches!(f.purity, Some(crate::ast::PurityLevel::Pure)) => {
                out.insert(f.name.clone());
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    collect_pure_fns(body, out);
                }
            }
            _ => {}
        }
    }
}

/// Collect `(module path, name)` for functions and enum variants inside a `mod`,
/// and the enum of each variant.
fn collect_module_members(
    items: &[Item],
    path: Option<&str>,
    out: &mut Vec<(String, String)>,
    variant_enums: &mut HashMap<(String, String), String>,
) {
    for item in items {
        match item {
            Item::Mod(m) => {
                let nested = match path {
                    Some(p) => format!("{}::{}", p, m.name),
                    None => m.name.clone(),
                };
                if let Some(body) = &m.body {
                    collect_module_members(body, Some(&nested), out, variant_enums);
                }
            }
            Item::Enum(e) => {
                if let Some(p) = path {
                    for v in &e.variants {
                        let variant = format!("{}_{}", e.name, v.name);
                        variant_enums.insert((p.to_string(), variant.clone()), e.name.clone());
                        out.push((p.to_string(), variant));
                    }
                }
            }
            Item::Fn(f) if !f.name.starts_with("__") => {
                if let Some(p) = path {
                    out.push((p.to_string(), f.name.clone()));
                }
            }
            _ => {}
        }
    }
}

impl<'a> Resolver<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            symbols: SymbolTable::new(),
            source,
            errors: Vec::new(),
            current_fn_name: None,
            in_contract: None,
            hoisted: 0,
            pure_fns: HashSet::new(),
            module_members: Vec::new(),
            module_variant_enums: HashMap::new(),
            module_path: Vec::new(),
            private_fns: HashMap::new(),
            function_paths: HashMap::new(),
            private_externs: HashMap::new(),
            in_extern: false,
            canonical: HashMap::new(),
            glob_imported: HashSet::new(),
            ambiguous: HashMap::new(),
            qualifications: Qualifications::default(),
            imports: Vec::new(),
            enum_variants: HashMap::new(),
        }
    }

    fn declarations_and_imports(&mut self, file: &File) {
        collect_module_members(
            &file.items,
            None,
            &mut self.module_members,
            &mut self.module_variant_enums,
        );
        collect_pure_fns(&file.items, &mut self.pure_fns);

        // First pass: collect all top-level declarations
        for item in &file.items {
            self.declare_item(item);
        }

        // Pass 1.5: resolve all `use` declarations (imports)
        for item in &file.items {
            self.resolve_uses(item);
        }
    }

    /// Refinement expansion runs before reference resolution. Reuse the
    /// ordinary declaration and import rules for struct literal owners.
    pub(crate) fn field_scopes(source: &'a str, file: &File) -> Self {
        let mut resolver = Self::new(source);
        resolver.declarations_and_imports(file);
        resolver
    }

    /// Find the nearest binding of the first component, then follow the
    /// remaining components inside that module (as in `resolve_path`).
    pub(crate) fn visible_type(&self, path: &[String], name: &str) -> Option<&str> {
        let mut parts = name.split("::");
        let mut name = parts.next()?;
        let mut scope = 0;
        let mut binding = self.symbols.lookup_in_scope(scope, name).map(|_| scope);
        for segment in path {
            let SymbolKind::Module { scope_id } =
                self.symbols.lookup_in_scope(scope, segment)?.kind
            else {
                return None;
            };
            scope = scope_id;
            if self.symbols.lookup_in_scope(scope, name).is_some() {
                binding = Some(scope);
            }
        }
        let mut owner = binding?;
        for part in parts {
            let SymbolKind::Module { scope_id } = self.symbols.lookup_in_scope(owner, name)?.kind
            else {
                return None;
            };
            owner = scope_id;
            name = part;
        }
        if self.ambiguous.contains_key(&(owner, name.to_string())) {
            // Leave the reference intact for the ordinary ambiguity diagnostic.
            return None;
        }
        self.canonical_of(owner, name).map(String::as_str)
    }

    /// Resolve names in a file
    pub fn resolve(&mut self, file: &File) -> Result<(), CompileError> {
        self.declarations_and_imports(file);
        // Second pass: resolve all references
        for item in &file.items {
            self.resolve_item(item);
        }

        // Return all errors collected during resolution
        if !self.errors.is_empty() {
            Err(CompileError::multiple(std::mem::take(&mut self.errors)))
        } else {
            Ok(())
        }
    }

    /// Get the symbol table (for type checking)
    pub fn into_symbols(self) -> SymbolTable {
        self.symbols
    }

    /// The symbol table plus the canonical path of every reference to a
    /// module item. Apply the latter to the resolved [`File`] with
    /// [`Qualifications::apply`] before monomorphization and lowering.
    pub fn into_parts(self) -> (SymbolTable, Qualifications) {
        (self.symbols, self.qualifications)
    }

    /// Resolve `file`, rewrite every reference to a module item to its
    /// canonical path ([`Qualifications::apply`]) and give the symbols of
    /// module items types written with canonical names, so a root
    /// `struct S` and `mod m { struct S }` stay apart from here on
    /// (issue #124): `m::S` everywhere, `S` for the root one.
    pub fn resolve_and_qualify(
        source: &str,
        mut file: File,
    ) -> Result<(File, SymbolTable), CompileError> {
        let mut resolver = Resolver::new(source);
        resolver.resolve(&file)?;
        let applied = resolver.qualifications.apply(&mut file);
        assert_eq!(
            applied,
            resolver.qualifications.len(),
            "internal error: a resolved name was not found when qualifying the AST"
        );
        let mut symbols = resolver.symbols;
        qualify::canonical_symbol_types(&mut symbols, &file, &resolver.imports);
        Ok((file, symbols))
    }

    /// Record the canonical path of an item just declared in the current
    /// scope under `name`.
    fn record_canonical(&mut self, name: &str) {
        let path = if self.module_path.is_empty() || self.in_extern {
            name.to_string()
        } else {
            format!("{}::{}", self.module_path.join("::"), name)
        };
        self.canonical
            .insert((self.symbols.current_scope(), name.to_string()), path);
    }

    /// Canonical path of the module item `name` found in `scope`, if it
    /// is one (locals, type parameters and modules have none).
    fn canonical_of(&self, scope: usize, name: &str) -> Option<&String> {
        self.canonical.get(&(scope, name.to_string()))
    }

    /// Report a use of a name that two glob imports bring into scope.
    /// Returns true when `name` (found in `scope`) is ambiguous.
    fn check_ambiguous(&mut self, scope: usize, name: &str, span: &Span) -> bool {
        let Some((first, second)) = self.ambiguous.get(&(scope, name.to_string())).cloned() else {
            return false;
        };
        self.errors.push(CompileError::resolve_with_hint(
            format!(
                "ambiguous name '{}': it is glob-imported from both `{}` and `{}`",
                name, first, second
            ),
            span.clone(),
            self.source,
            format!(
                "call it by its full path (`{}`), or import the one you mean explicitly",
                first
            ),
        ));
        true
    }

    // === First pass: Declare all items ===

    fn declare_item(&mut self, item: &Item) {
        match item {
            Item::Fn(fn_decl) => self.declare_fn(fn_decl),
            Item::Struct(struct_decl) => self.declare_struct(struct_decl),
            Item::Enum(enum_decl) => self.declare_enum(enum_decl),
            Item::Const(const_decl) => self.declare_const(const_decl),
            Item::Opaque(opaque_decl) => self.declare_opaque(opaque_decl),
            Item::Extern(extern_block) => self.declare_extern(extern_block),
            Item::Use(_) => {} // Use declarations handled later
            Item::Mod(mod_decl) => self.declare_mod(mod_decl),
            // Impl blocks and trait declarations are desugared away before
            // resolve; if one leaks through it's a driver bug, but skipping
            // is forward-compatible.
            Item::Impl(_) | Item::Trait(_) => {}
            Item::TypeAlias(a) => self.declare_type_alias(a),
        }
    }

    /// A type alias is declared like an opaque type so that its name
    /// can't be reused by another item in the same scope and `use` can
    /// name it. No type refers to it any more: `crate::refine::prepare`
    /// has already replaced every use by the base type.
    fn declare_type_alias(&mut self, alias: &crate::ast::TypeAliasDecl) {
        let symbol = Symbol {
            name: alias.name.clone(),
            kind: SymbolKind::Opaque,
            ty: alias.ty.clone(),
            span: alias.span.clone(),
        };
        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            self.record_canonical(&alias.name);
        }
    }

    fn declare_mod(&mut self, mod_decl: &crate::ast::ModDecl) {
        // For inline modules (body is Some), create a module scope and declare items inside it
        if let Some(body) = &mod_decl.body {
            // Create a new scope for this module
            let scope_id = self.symbols.enter_module_scope();
            self.module_path.push(mod_decl.name.clone());

            // Declare all items inside the module scope
            for item in body {
                self.declare_item(item);
            }
            self.module_path.pop();

            // Exit back to parent scope
            self.symbols.exit_scope();

            // Register the module name in the parent scope
            let symbol = Symbol {
                name: mod_decl.name.clone(),
                kind: SymbolKind::Module { scope_id },
                ty: TypeExpr::Void,
                span: mod_decl.span.clone(),
            };

            if let Err(sym) = self.symbols.define(symbol) {
                self.error_redefinition(&sym.name, &sym.span);
            }
        }
        // External modules (body is None) should have been expanded by ModuleLoader
    }

    fn declare_fn(&mut self, fn_decl: &FnDecl) {
        let param_types: Vec<TypeExpr> = fn_decl.params.iter().map(|p| p.ty.clone()).collect();
        let fn_type = fn_type(param_types, fn_decl.return_type.clone(), fn_decl.is_unsafe);

        let symbol = Symbol {
            name: fn_decl.name.clone(),
            kind: SymbolKind::Function {
                is_unsafe: fn_decl.is_unsafe,
                generic_params: fn_decl.generics.iter().map(|p| p.name.clone()).collect(),
                variadic: false,
            },
            ty: fn_type,
            span: fn_decl.span.clone(),
        };

        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            self.record_canonical(&fn_decl.name);
            // The existing ABI joins path components with `__`. Distinct
            // source paths must never share a proof record or C definition.
            let canonical = self
                .canonical_of(self.symbols.current_scope(), &fn_decl.name)
                .expect("just recorded the function's canonical path")
                .clone();
            let key = canonical.replace("::", "__");
            if let Some(previous) = self.function_paths.get(&key) {
                self.errors.push(CompileError::resolve_with_hint(
                    format!("functions `{previous}` and `{canonical}` share the generated name `{key}`"),
                    fn_decl.span.clone(),
                    self.source,
                    "rename a function or module so joining the path components with `__` gives distinct names",
                ));
            } else {
                self.function_paths.insert(key, canonical.clone());
            }
            if !fn_decl.is_pub && !self.module_path.is_empty() && !self.in_extern {
                self.private_fns.insert(canonical, self.module_path.clone());
            }
        }
    }

    /// The module that declares the private function `canonical`, when
    /// the code being resolved (in `self.module_path`) may not use it.
    fn private_owner(&self, canonical: &str) -> Option<&Vec<String>> {
        self.private_fns
            .get(canonical)
            .filter(|owner| !self.module_path.starts_with(owner))
    }

    /// The module that declares the extern function `name` found in
    /// `scope`, when the code being resolved may not use it (#177).
    fn private_extern_owner(&self, scope: usize, name: &str) -> Option<&Vec<String>> {
        self.private_externs
            .get(&(scope, name.to_string()))
            .filter(|owner| !self.module_path.starts_with(owner))
    }

    /// Whether the item `name` found in `scope` (canonical path
    /// `canonical`) is private to a module the current code is outside.
    fn is_private_here(&self, scope: usize, name: &str, canonical: &str) -> bool {
        self.private_owner(canonical).is_some() || self.private_extern_owner(scope, name).is_some()
    }

    /// Report a reference to a module-private function (or an extern
    /// function declared in a module, #177) found as `name` in `scope`,
    /// from outside its module. Returns true when one was reported.
    fn check_private_at(&mut self, scope: usize, name: &str, canonical: &str, span: &Span) -> bool {
        if let Some(owner) = self.private_extern_owner(scope, name) {
            let module = owner.join("::");
            self.errors.push(CompileError::resolve_with_hint(
                format!(
                    "extern function '{}' is private to module '{}'",
                    name, module
                ),
                span.clone(),
                self.source,
                format!(
                    "functions of an `extern` block are visible only inside the module that \
                     declares it; add a `pub fn` wrapper in `{}` that calls `{}`",
                    module, name
                ),
            ));
            return true;
        }
        self.check_private(canonical, span)
    }

    /// Report a reference to a module-private function from outside its
    /// module (#45). Returns true when one was reported.
    fn check_private(&mut self, canonical: &str, span: &Span) -> bool {
        // The prelude is one trusted unit: its modules share private
        // helpers (`mem::alloc_array`, #217) that user code can't call.
        if span.start >= crate::diag::files::PRELUDE_BASE {
            return false;
        }
        let Some(owner) = self.private_owner(canonical) else {
            return false;
        };
        let module = owner.join("::");
        let name = canonical
            .rsplit("::")
            .next()
            .unwrap_or(canonical)
            .to_string();
        self.errors.push(CompileError::resolve_with_hint(
            format!("function '{}' is private to module '{}'", name, module),
            span.clone(),
            self.source,
            format!(
                "declare it `pub fn {}` in module `{}` to use it from other modules",
                name, module
            ),
        ));
        true
    }

    fn declare_struct(&mut self, struct_decl: &StructDecl) {
        let symbol = Symbol {
            name: struct_decl.name.clone(),
            kind: SymbolKind::Struct,
            ty: TypeExpr::Named(struct_decl.name.clone()),
            span: struct_decl.span.clone(),
        };

        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            // Generic structs too (#132): mono names each instantiation
            // after the canonical path (`m__Box_i32`).
            self.record_canonical(&struct_decl.name);
        }
    }

    fn declare_enum(&mut self, enum_decl: &crate::ast::EnumDecl) {
        let symbol = Symbol {
            name: enum_decl.name.clone(),
            kind: SymbolKind::Enum,
            ty: TypeExpr::Named(enum_decl.name.clone()),
            span: enum_decl.span.clone(),
        };

        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            self.record_canonical(&enum_decl.name);
        }

        self.enum_variants.insert(
            (self.symbols.current_scope(), enum_decl.name.clone()),
            enum_decl
                .variants
                .iter()
                .map(|v| format!("{}_{}", enum_decl.name, v.name))
                .collect(),
        );
        // Declare each variant as a constant (e.g., Color_Red, Color_Green)
        for variant in &enum_decl.variants {
            let variant_name = format!("{}_{}", enum_decl.name, variant.name);
            let variant_symbol = Symbol {
                name: variant_name,
                kind: SymbolKind::Constant,
                ty: TypeExpr::Named(enum_decl.name.clone()),
                span: variant.span.clone(),
            };

            if let Err(sym) = self.symbols.define(variant_symbol) {
                self.error_redefinition(&sym.name, &sym.span);
            } else {
                self.record_canonical(&format!("{}_{}", enum_decl.name, variant.name));
            }
        }
    }

    fn declare_const(&mut self, const_decl: &crate::ast::ConstDecl) {
        let symbol = Symbol {
            name: const_decl.name.clone(),
            kind: SymbolKind::Constant,
            ty: const_decl.ty.clone(),
            span: const_decl.span.clone(),
        };

        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            self.record_canonical(&const_decl.name);
        }
    }

    fn declare_opaque(&mut self, opaque_decl: &crate::ast::OpaqueDecl) {
        let symbol = Symbol {
            name: opaque_decl.name.clone(),
            kind: SymbolKind::Opaque,
            ty: TypeExpr::Named(opaque_decl.name.clone()),
            span: opaque_decl.span.clone(),
        };

        if let Err(sym) = self.symbols.define(symbol) {
            self.error_redefinition(&sym.name, &sym.span);
        } else {
            // Opaque types keep their C name wherever they are declared.
            let in_extern = std::mem::replace(&mut self.in_extern, true);
            self.record_canonical(&opaque_decl.name);
            self.in_extern = in_extern;
        }
    }

    fn declare_extern(&mut self, extern_block: &ExternBlock) {
        let in_extern = std::mem::replace(&mut self.in_extern, true);
        self.declare_extern_items(extern_block);
        self.in_extern = in_extern;
    }

    fn declare_extern_items(&mut self, extern_block: &ExternBlock) {
        for item in &extern_block.items {
            match item {
                ExternItem::Fn(fn_proto) => {
                    let param_types: Vec<TypeExpr> =
                        fn_proto.params.iter().map(|p| p.ty.clone()).collect();
                    // Every function in an `extern` block is unsafe to
                    // call, whether it is declared `fn` or `unsafe fn`:
                    // the compiler cannot check what C does (#167).
                    let fn_ty = fn_type(param_types, fn_proto.return_type.clone(), true);

                    let symbol = Symbol {
                        name: fn_proto.name.clone(),
                        kind: SymbolKind::Function {
                            is_unsafe: true, // All extern functions are unsafe to call
                            generic_params: fn_proto
                                .generics
                                .iter()
                                .map(|p| p.name.clone())
                                .collect(),
                            variadic: fn_proto.variadic,
                        },
                        ty: fn_ty,
                        span: fn_proto.span.clone(),
                    };

                    if let Err(sym) = self.symbols.define(symbol) {
                        self.error_redefinition(&sym.name, &sym.span);
                    } else {
                        self.record_canonical(&fn_proto.name);
                        if !self.module_path.is_empty() {
                            self.private_externs.insert(
                                (self.symbols.current_scope(), fn_proto.name.clone()),
                                self.module_path.clone(),
                            );
                        }
                    }
                }
                ExternItem::Struct(struct_decl) => self.declare_struct(struct_decl),
                ExternItem::Enum(enum_decl) => self.declare_enum(enum_decl),
                ExternItem::Opaque(opaque_decl) => self.declare_opaque(opaque_decl),
            }
        }
    }

    // === Pass 1.5: Resolve `use` declarations ===

    fn resolve_uses(&mut self, item: &Item) {
        match item {
            Item::Use(use_decl) => self.resolve_use(use_decl),
            Item::Mod(mod_decl) => {
                // Recursively resolve uses inside modules
                if let Some(body) = &mod_decl.body {
                    // Enter the module's scope
                    if let Some(sym) = self.symbols.lookup(&mod_decl.name)
                        && let SymbolKind::Module { scope_id } = sym.kind
                    {
                        let old = self.symbols.set_scope(scope_id);
                        self.module_path.push(mod_decl.name.clone());
                        for inner_item in body {
                            self.resolve_uses(inner_item);
                        }
                        self.module_path.pop();
                        self.symbols.set_scope(old);
                    }
                }
            }
            _ => {}
        }
    }

    fn member_hint(&self, module: &str, name: &str, scope: usize) -> Option<String> {
        let members = self.symbols.scope_symbols(scope);
        let similar = members
            .iter()
            .filter(|s| {
                !s.name.starts_with("__")
                    && !self.is_private_here(scope, &s.name, &format!("{module}::{}", s.name))
            })
            .map(|s| {
                let distance = if matches!(name, "length" | "size") && s.name == "len" {
                    0
                } else {
                    Self::edit_distance(name, &s.name)
                };
                (distance, &s.name)
            })
            .filter(|(d, _)| *d <= 3)
            .min();
        let mut hints = Vec::new();
        if let Some((_, candidate)) = similar {
            hints.push(format!("did you mean `{module}::{candidate}`?"));
        }
        if crate::prelude::is_module(module) {
            hints.push(format!("see `fastc doc {module}`"));
        }
        (!hints.is_empty()).then(|| hints.join(" "))
    }

    fn missing_member(&mut self, decl: &UseDecl, scope: usize, name: &str) {
        let module = decl.path.join("::");
        let message = format!("'{name}' not found in module '{module}'");
        let error = match self.member_hint(&module, name, scope) {
            Some(hint) => {
                CompileError::resolve_with_hint(message, decl.span.clone(), self.source, hint)
            }
            None => CompileError::resolve(message, decl.span.clone(), self.source),
        };
        self.errors.push(error);
    }

    /// `did you mean `m`?` for an unknown module `name`: the closest
    /// module at the root, the prelude's included (`utf61` -> `utf16`).
    fn module_hint(&self, name: &str) -> Option<String> {
        self.symbols
            .scope_symbols(0)
            .iter()
            .filter(|s| matches!(s.kind, SymbolKind::Module { .. }) && !s.name.starts_with("__"))
            .map(|s| (Self::edit_distance(name, &s.name), &s.name))
            .filter(|(d, _)| *d <= 2 && *d < name.len())
            .min()
            .map(|(_, m)| format!("did you mean `{m}`? `fastc doc` lists the standard modules"))
    }

    fn resolve_use(&mut self, use_decl: &UseDecl) {
        // Walk the path segments to find the target module scope
        let mut current_scope_id = None;

        for (i, segment) in use_decl.path.iter().enumerate() {
            let sym = if let Some(scope_id) = current_scope_id {
                self.symbols.lookup_in_scope(scope_id, segment).cloned()
            } else {
                self.symbols.lookup(segment).cloned()
            };

            match sym {
                Some(s) => {
                    if let SymbolKind::Module { scope_id } = s.kind {
                        current_scope_id = Some(scope_id);
                    } else if i < use_decl.path.len() - 1 {
                        // Intermediate segment is not a module
                        self.errors.push(CompileError::resolve(
                            format!("'{}' is not a module", segment),
                            use_decl.span.clone(),
                            self.source,
                        ));
                        return;
                    } else {
                        // Last segment is a non-module item — only valid for UseItems::Module
                        // which means `use path;` importing the name itself
                        current_scope_id = None;
                    }
                }
                None => {
                    if i == 0 && segment == "std" {
                        let rest = use_decl.path[1..].join("::");
                        let path = match &use_decl.items {
                            UseItems::Single(item) if !rest.is_empty() => format!("{rest}::{item}"),
                            _ => "io::println".to_string(),
                        };
                        self.errors.push(CompileError::resolve_with_hint(
                            "module 'std' not found",
                            use_decl.span.clone(),
                            self.source,
                            format!(
                                "fastC has no std:: prefix. Write `use {path};` or call `{path}`"
                            ),
                        ));
                        return;
                    }
                    let message = format!("module '{}' not found", segment);
                    self.errors.push(match self.module_hint(segment) {
                        Some(hint) => CompileError::resolve_with_hint(
                            message,
                            use_decl.span.clone(),
                            self.source,
                            hint,
                        ),
                        None => CompileError::resolve(message, use_decl.span.clone(), self.source),
                    });
                    return;
                }
            }
        }

        let Some(target_scope) = current_scope_id else {
            // The path resolved to a non-module (shouldn't happen if path is correct)
            return;
        };

        match &use_decl.items {
            UseItems::Single(name) => {
                if let Some(sym) = self.symbols.lookup_in_scope(target_scope, name) {
                    let imported = sym.clone();
                    if let Some(c) = self.canonical_of(target_scope, name).cloned()
                        && self.check_private_at(target_scope, name, &c, &use_decl.span)
                    {
                        return;
                    }
                    let is_enum = imported.kind == SymbolKind::Enum;
                    self.import_explicit(imported, target_scope);
                    if is_enum {
                        self.import_variants(name, target_scope);
                    }
                } else {
                    self.missing_member(use_decl, target_scope, name);
                }
            }
            UseItems::Multiple(names) => {
                for name in names {
                    if let Some(sym) = self.symbols.lookup_in_scope(target_scope, name) {
                        let imported = sym.clone();
                        if let Some(c) = self.canonical_of(target_scope, name).cloned()
                            && self.check_private_at(target_scope, name, &c, &use_decl.span)
                        {
                            continue;
                        }
                        let is_enum = imported.kind == SymbolKind::Enum;
                        self.import_explicit(imported, target_scope);
                        if is_enum {
                            self.import_variants(name, target_scope);
                        }
                    } else {
                        self.missing_member(use_decl, target_scope, name);
                    }
                }
            }
            UseItems::Glob => {
                let all_symbols = self.symbols.scope_symbols(target_scope);
                for sym in all_symbols {
                    // Skip sub-modules in glob imports
                    if matches!(sym.kind, SymbolKind::Module { .. }) {
                        continue;
                    }
                    // A glob brings in only what the importer may use.
                    if self
                        .canonical_of(target_scope, &sym.name)
                        .is_some_and(|c| self.is_private_here(target_scope, &sym.name, c))
                    {
                        continue;
                    }
                    if sym.kind == SymbolKind::Enum
                        && let Some(vs) = self
                            .enum_variants
                            .get(&(target_scope, sym.name.clone()))
                            .cloned()
                    {
                        self.enum_variants
                            .insert((self.symbols.current_scope(), sym.name.clone()), vs);
                    }
                    self.import_glob(sym, target_scope);
                }
            }
            UseItems::Module => {
                // `use path;` — the module name is already registered by declare_mod
                // Nothing to do here
            }
        }
    }

    /// `use m::name;`: define the imported symbol in the current scope.
    /// It replaces a glob-imported name; it conflicts with an item
    /// declared in the scope or another explicit import.
    fn import_explicit(&mut self, sym: Symbol, from_scope: usize) {
        let key = (self.symbols.current_scope(), sym.name.clone());
        let canonical = self.canonical_of(from_scope, &sym.name).cloned();
        if self.glob_imported.remove(&key) {
            self.ambiguous.remove(&key);
            self.symbols.redefine(sym);
        } else if let Err(s) = self.symbols.define(sym) {
            self.error_redefinition(&s.name, &s.span);
            return;
        }
        self.imports.push((key.0, key.1.clone(), from_scope));
        match canonical {
            Some(c) => self.canonical.insert(key, c),
            None => self.canonical.remove(&key),
        };
    }

    /// `use m::E;` of an enum brings its variants `E_V` along (RFC 0011,
    /// since 1.6, #292), as a glob would: an item declared here, or an
    /// explicit import, under a variant's name takes precedence, and a
    /// variant that is already imported (`use m::{E, E_V};`, the 1.5
    /// spelling) is not imported twice.
    fn import_variants(&mut self, enum_name: &str, from_scope: usize) {
        let Some(variants) = self
            .enum_variants
            .get(&(from_scope, enum_name.to_string()))
            .cloned()
        else {
            return;
        };
        let here = self.symbols.current_scope();
        for v in &variants {
            let Some(sym) = self.symbols.lookup_in_scope(from_scope, v).cloned() else {
                continue;
            };
            if self.symbols.lookup_in_scope(here, v).is_some()
                && self.canonical_of(here, v).is_some()
                && self.canonical_of(here, v) == self.canonical_of(from_scope, v)
            {
                continue;
            }
            self.import_glob(sym, from_scope);
        }
        self.enum_variants
            .insert((here, enum_name.to_string()), variants);
    }

    /// `use m::*;`: define one glob-imported symbol in the current scope.
    /// Items declared in the scope and explicit imports win; two globs
    /// bringing in different items under one name make it ambiguous.
    fn import_glob(&mut self, sym: Symbol, from_scope: usize) {
        let key = (self.symbols.current_scope(), sym.name.clone());
        let canonical = self.canonical_of(from_scope, &sym.name).cloned();
        if self.symbols.define(sym).is_ok() {
            self.imports.push((key.0, key.1.clone(), from_scope));
            self.glob_imported.insert(key.clone());
            if let Some(c) = canonical {
                self.canonical.insert(key, c);
            }
            return;
        }
        if self.glob_imported.contains(&key) {
            let existing = self.canonical.get(&key).cloned();
            if let (Some(first), Some(second)) = (existing, canonical)
                && first != second
            {
                self.ambiguous.entry(key).or_insert((first, second));
            }
        }
    }

    // === Second pass: Resolve references ===

    fn resolve_item(&mut self, item: &Item) {
        match item {
            Item::Fn(fn_decl) => self.resolve_fn(fn_decl),
            Item::Struct(struct_decl) => self.resolve_struct(struct_decl),
            // Payload types (RFC 0011) name other types.
            Item::Enum(enum_decl) => {
                // A generic enum's payloads may name its type parameters.
                self.symbols.enter_scope();
                for tp in &enum_decl.generics {
                    let _ = self.symbols.define(Symbol {
                        name: tp.name.clone(),
                        kind: SymbolKind::TypeParam {
                            bounds: tp.bounds.clone(),
                        },
                        ty: TypeExpr::Named(tp.name.clone()),
                        span: tp.span.clone(),
                    });
                }
                for v in &enum_decl.variants {
                    for ty in v.fields.iter().flatten() {
                        self.resolve_type(ty);
                    }
                }
                self.symbols.exit_scope();
            }
            Item::Const(const_decl) => self.resolve_const(const_decl),
            Item::Opaque(_) => {} // Opaque types don't reference other names
            Item::Extern(extern_block) => self.resolve_extern(extern_block),
            Item::Use(_) => {} // Use declarations resolved in pass 1.5
            Item::Mod(mod_decl) => self.resolve_mod(mod_decl),
            Item::Impl(_) | Item::Trait(_) => {} // Desugared away before resolve.
            Item::TypeAlias(a) => self.resolve_type_alias(a),
        }
    }

    /// The base type, and the `where` predicate with `self` in scope.
    fn resolve_type_alias(&mut self, alias: &crate::ast::TypeAliasDecl) {
        self.resolve_type(&alias.ty);
        if let Some(pred) = &alias.refinement {
            self.symbols.enter_scope();
            let _ = self.symbols.define(Symbol {
                name: "self".to_string(),
                kind: SymbolKind::Variable,
                ty: alias.ty.clone(),
                span: alias.span.clone(),
            });
            self.resolve_spec_expr(pred, ContractKind::Refinement);
            self.symbols.exit_scope();
        }
    }

    /// Resolve a specification expression (`where`, `@assert`,
    /// `@invariant`, a ghost initializer): the contract rules apply, so
    /// it can't call anything.
    /// The fix-it for calls in an `@assert` (the error is reported by
    /// [`Self::check_contract_expr`]): bind each call to a local on the line
    /// before and assert over the local, e.g. `@assert(f(x) == 3);` becomes
    /// `let got = f(x);` then `@assert(got == 3);`. `fastc fix` applies it.
    fn hoist_assert_calls(&mut self, cond: &Expr, span: &crate::ast::Span) {
        fn outer_calls<'e>(e: &'e Expr, pure: &HashSet<String>, out: &mut Vec<&'e Expr>) {
            match e {
                Expr::Call { callee, .. } => {
                    let keep = match callee.as_ref() {
                        Expr::Ident { name, .. } => {
                            name != "old"
                                && name != "len"
                                && !pure.contains(name.rsplit("::").next().unwrap_or(name))
                        }
                        _ => true,
                    };
                    if keep {
                        out.push(e);
                    }
                }
                Expr::Binary { lhs, rhs, .. } => {
                    outer_calls(lhs, pure, out);
                    outer_calls(rhs, pure, out);
                }
                Expr::Unary { operand, .. }
                | Expr::Paren { inner: operand, .. }
                | Expr::Cast { expr: operand, .. } => outer_calls(operand, pure, out),
                _ => {}
            }
        }
        let mut calls = Vec::new();
        outer_calls(cond, &self.pure_fns, &mut calls);
        let src = self.source;
        if calls.is_empty()
            || calls.len() > 3
            || span.end > src.len()
            || !src.is_char_boundary(span.start)
            || !src.is_char_boundary(span.end)
        {
            return;
        }
        let line_start = src[..span.start].rfind('\n').map_or(0, |i| i + 1);
        let indent = &src[line_start..span.start];
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            return;
        }
        let mut names = Vec::new();
        for call in &calls {
            let c = call.span();
            if c.start < span.start || c.end > span.end || !src.is_char_boundary(c.start) {
                return;
            }
            let name = loop {
                self.hoisted += 1;
                let n = self.hoisted;
                let name = if n == 1 {
                    "got".to_string()
                } else {
                    format!("got{n}")
                };
                if self.symbols.lookup(&name).is_none() {
                    break name;
                }
            };
            names.push((c, name));
        }
        let mut lets = String::new();
        for (c, name) in &names {
            lets.push_str(&format!("let {} = {};\n{}", name, &src[c.clone()], indent));
        }
        let mut stmt = src[span.start..span.end].to_string();
        // From the back, so earlier offsets stay valid.
        for (c, name) in names.iter().rev() {
            stmt.replace_range(c.start - span.start..c.end - span.start, name);
        }
        crate::fixit::registry::push(crate::fixit::Fixit::new(
            span.clone(),
            format!("{}{}", lets, stmt),
            "bind the call in @assert to a local",
        ));
    }

    fn resolve_spec_expr(&mut self, expr: &Expr, kind: ContractKind) {
        let prev = self.in_contract.replace(kind);
        if self.check_contract_expr(expr, kind) {
            self.resolve_expr(expr);
        }
        self.in_contract = prev;
    }

    fn resolve_mod(&mut self, mod_decl: &crate::ast::ModDecl) {
        // For inline modules, switch to the module's scope and resolve items
        if let Some(body) = &mod_decl.body
            && let Some(sym) = self.symbols.lookup(&mod_decl.name)
            && let SymbolKind::Module { scope_id } = sym.kind
        {
            let old = self.symbols.set_scope(scope_id);
            self.module_path.push(mod_decl.name.clone());
            for item in body {
                self.resolve_item(item);
            }
            self.module_path.pop();
            self.symbols.set_scope(old);
        }
    }

    fn resolve_fn(&mut self, fn_decl: &FnDecl) {
        // Stash the prior current-fn so nested fns (impl methods,
        // closures lifted to siblings) leave the outer state intact
        // when they pop. Lambda-detection in `error_undefined` keys
        // off the prefix of this name.
        let prev_fn_name = self.current_fn_name.replace(fn_decl.name.clone());

        // Enter function scope
        self.symbols.enter_scope();

        // Declare type parameters first so parameter types and the return
        // type can reference them (`fn id[T](x: T) -> T`).
        for tp in &fn_decl.generics {
            let symbol = Symbol {
                name: tp.name.clone(),
                kind: SymbolKind::TypeParam {
                    bounds: tp.bounds.clone(),
                },
                // Use TypeExpr::Named with the param's own name as the type;
                // monomorphization substitutes this for the concrete type.
                ty: TypeExpr::Named(tp.name.clone()),
                span: tp.span.clone(),
            };
            if let Err(sym) = self.symbols.define(symbol) {
                self.error_redefinition(&sym.name, &sym.span);
            }
        }

        // Declare parameters
        for param in &fn_decl.params {
            let symbol = Symbol {
                name: param.name.clone(),
                kind: SymbolKind::Variable,
                ty: param.ty.clone(),
                span: param.span.clone(),
            };

            if let Err(sym) = self.symbols.define(symbol) {
                self.error_redefinition(&sym.name, &sym.span);
            }

            // Resolve type references in parameter type
            self.resolve_type(&param.ty);
        }

        // Resolve return type
        self.resolve_type(&fn_decl.return_type);

        self.resolve_contracts(fn_decl);

        // A predicate's expression is a specification (RFC 0023).
        if let Some(value) = fn_decl.pred_body() {
            self.resolve_spec_expr(value, ContractKind::Pred);
        } else {
            // Resolve function body
            self.resolve_block(&fn_decl.body);
        }

        // Exit function scope
        self.symbols.exit_scope();
        self.current_fn_name = prev_fn_name;
    }

    /// `@requires` / `@ensures` clauses (issue #119). In 1.x a contract
    /// is a side-effect-free expression over the parameters, constants
    /// and, in `@ensures`, `result`: the runtime check evaluates it, so
    /// a call would run (and could have effects) at check time, and the
    /// discharger can't reason about it. Calls (`old(x)` and `len(s)`
    /// included) are rejected with a diagnostic naming the supported
    /// form, and every name must resolve, so an accepted contract always
    /// lowers to valid C.
    fn resolve_contracts(&mut self, fn_decl: &FnDecl) {
        for (clauses, kind) in [
            (&fn_decl.requires, ContractKind::Requires),
            (&fn_decl.ensures, ContractKind::Ensures),
        ] {
            for clause in clauses {
                self.symbols.enter_scope();
                if kind == ContractKind::Ensures && !matches!(fn_decl.return_type, TypeExpr::Void) {
                    // `result` is the return value; it shadows a
                    // parameter of the same name, as in lowering.
                    let _ = self.symbols.define(Symbol {
                        name: "result".to_string(),
                        kind: SymbolKind::Variable,
                        ty: fn_decl.return_type.clone(),
                        span: clause.span(),
                    });
                }
                self.in_contract = Some(kind);
                if self.check_contract_expr(clause, kind) {
                    self.resolve_expr(clause);
                }
                self.in_contract = None;
                self.symbols.exit_scope();
            }
        }
        // A function's `@decreases` (#294) reads its parameters on entry.
        for clause in fn_decl.decreases.iter().flat_map(|d| d.exprs.iter()) {
            let kind = ContractKind::Decreases;
            self.in_contract = Some(kind);
            if self.check_contract_expr(clause, kind) {
                self.resolve_expr(clause);
            }
            self.in_contract = None;
        }
    }

    /// Report the constructs a contract may not contain. Returns false
    /// when it reported something (the clause is then not resolved
    /// further, to avoid a second, less helpful error for the same name).
    fn check_contract_expr(&mut self, expr: &Expr, kind: ContractKind) -> bool {
        let at = kind.annotation();
        match expr {
            Expr::Call { callee, args, span } => {
                // A call to a named function (RFC 0023): whether it is
                // pure and terminating is the annotation check's job.
                if kind.allows_calls()
                    && let Expr::Ident { name, .. } = callee.as_ref()
                    && name != "old"
                    && name != "len"
                {
                    let is_fn = name.contains("::")
                        || matches!(
                            self.symbols.lookup(name).map(|s| &s.kind),
                            Some(SymbolKind::Function { .. })
                        );
                    if !is_fn {
                        let what = match self.symbols.lookup(name).map(|s| &s.kind) {
                            Some(SymbolKind::Variable) => "a variable",
                            Some(_) => "not a function",
                            None => "not defined",
                        };
                        self.errors.push(CompileError::resolve_with_hint(
                            format!("`{name}` in {at} is {what}: only functions can be called"),
                            span.clone(),
                            self.source,
                            "a specification may call a `@purity(pure)` function or a `pred`, \
                             by name (RFC 0023)",
                        ));
                        return false;
                    }
                    let mut ok = true;
                    for a in args {
                        ok &= self.check_contract_expr(a, kind);
                    }
                    return ok;
                }
                let (message, hint) = match callee.as_ref() {
                    Expr::Ident { name, .. } if name == "old" => (
                        format!("`old(...)` is not supported in {at} yet"),
                        "contracts in fastC 1.x can't capture a value on entry; state the \
                         postcondition in terms of the parameters and `result`"
                            .to_string(),
                    ),
                    Expr::Ident { name, .. } if name == "len" => (
                        format!("`len(...)` is not allowed in {at}"),
                        "use the `.len` field instead: `s.len` for a slice, \
                         `deref(v).len > 0` for a `ref(Vec[T])` (`s.data.len` for a `Str`)"
                            .to_string(),
                    ),
                    // A measure is not a specification: no call (RFC 0023
                    // inlines calls only into contract clauses).
                    _ if matches!(kind, ContractKind::Decreases) => (
                        format!("function calls are not allowed in {at}"),
                        format!(
                            "bind the call to a local first and use the local: \
                             `let n = vec::len(addr(v));` then `{at}(n - i)`; {at} is a \
                             side-effect-free integer expression over locals, parameters, \
                             fields, `at(...)` and operators"
                        ),
                    ),
                    _ if matches!(kind, ContractKind::Ghost) => (
                        format!("function calls are not allowed in {at}"),
                        "bind the call to an ordinary local first and use the local; \
                         a ghost initializer is a side-effect-free expression"
                            .to_string(),
                    ),
                    _ if matches!(kind, ContractKind::Refinement) => (
                        format!("function calls are not allowed in {at}"),
                        "a refinement predicate is a side-effect-free expression over `self` \
                         and constants; state the condition with operators"
                            .to_string(),
                    ),
                    _ => (
                        format!("only a named function can be called in {at}"),
                        "a specification may call a `@purity(pure)` function or a `pred` by \
                         name (RFC 0023), not through a pointer or a field"
                            .to_string(),
                    ),
                };
                self.errors.push(CompileError::resolve_with_hint(
                    message,
                    span.clone(),
                    self.source,
                    hint,
                ));
                false
            }
            Expr::Ident { name, span } if !name.contains("::") => {
                match self.symbols.lookup(name).map(|s| s.kind.clone()) {
                    None if name == "result"
                        && matches!(kind, ContractKind::Requires | ContractKind::Ensures) =>
                    {
                        let (message, hint) = match kind {
                            ContractKind::Requires => (
                                "`result` is only available in @ensures",
                                "@requires is checked on entry, before there is a return value",
                            ),
                            _ => (
                                "`result` is not available in @ensures: the function returns void",
                                "an @ensures on a void function can only state facts about \
                                 the parameters",
                            ),
                        };
                        self.errors.push(CompileError::resolve_with_hint(
                            message.to_string(),
                            span.clone(),
                            self.source,
                            hint,
                        ));
                        false
                    }
                    Some(SymbolKind::Function { .. }) | Some(SymbolKind::Module { .. }) => {
                        self.errors.push(CompileError::resolve(
                            format!("'{name}' can't be used in {at}: {}", kind.scope_hint()),
                            span.clone(),
                            self.source,
                        ));
                        false
                    }
                    _ => true,
                }
            }
            Expr::Binary { lhs, rhs, .. }
            | Expr::At {
                base: lhs,
                index: rhs,
                ..
            } => {
                let l = self.check_contract_expr(lhs, kind);
                self.check_contract_expr(rhs, kind) && l
            }
            Expr::Unary { operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Field { base: operand, .. }
            | Expr::Cast { expr: operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => self.check_contract_expr(operand, kind),
            Expr::UnwrapOr { value, default, .. } => {
                let v = self.check_contract_expr(value, kind);
                self.check_contract_expr(default, kind) && v
            }
            Expr::IntFn { args, .. } => {
                let mut ok = true;
                for a in args {
                    ok &= self.check_contract_expr(a, kind);
                }
                ok
            }
            Expr::StructLit { fields, .. } => {
                // Check every field, so each problem is reported.
                let mut ok = true;
                for f in fields {
                    ok &= self.check_contract_expr(&f.value, kind);
                }
                ok
            }
            // The body is checked when the quantifier is resolved, with its
            // variable in scope.
            Expr::Quant { lo, hi, .. } => {
                let l = self.check_contract_expr(lo, kind);
                self.check_contract_expr(hi, kind) && l
            }
            Expr::ArrayLit { elems, .. } => {
                let mut ok = true;
                for x in elems {
                    ok &= self.check_contract_expr(x, kind);
                }
                ok
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                let b = self.check_contract_expr(base, kind);
                let l = self.check_contract_expr(lo, kind);
                self.check_contract_expr(hi, kind) && b && l
            }
            _ => true,
        }
    }

    fn resolve_struct(&mut self, struct_decl: &StructDecl) {
        // Generic structs scope their type parameters during field-type
        // resolution so the field types may reference them. The scope is
        // ephemeral — only used for resolving the field types.
        if !struct_decl.generics.is_empty() {
            self.symbols.enter_scope();
            for tp in &struct_decl.generics {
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
        }

        for field in &struct_decl.fields {
            self.resolve_type(&field.ty);
        }

        if !struct_decl.generics.is_empty() {
            self.symbols.exit_scope();
        }
    }

    fn resolve_const(&mut self, const_decl: &crate::ast::ConstDecl) {
        self.resolve_type(&const_decl.ty);
        self.resolve_const_expr(&const_decl.value);
    }

    fn resolve_extern(&mut self, extern_block: &ExternBlock) {
        for item in &extern_block.items {
            match item {
                ExternItem::Fn(fn_proto) => {
                    for param in &fn_proto.params {
                        self.resolve_type(&param.ty);
                    }
                    self.resolve_type(&fn_proto.return_type);
                }
                ExternItem::Struct(struct_decl) => self.resolve_struct(struct_decl),
                ExternItem::Enum(_) => {}
                ExternItem::Opaque(_) => {}
            }
        }
    }

    fn resolve_block(&mut self, block: &Block) {
        self.symbols.enter_scope();

        for stmt in &block.stmts {
            self.resolve_stmt(stmt);
        }

        self.symbols.exit_scope();
    }

    fn resolve_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => {
                // Resolve the initializer first (can't reference the variable being declared)
                self.resolve_expr(init);
                self.resolve_type(ty);

                // Then declare the variable
                let symbol = Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    ty: ty.clone(),
                    span: span.clone(),
                };

                if let Err(sym) = self.symbols.define(symbol) {
                    self.error_redefinition(&sym.name, &sym.span);
                }
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.resolve_expr(lhs);
                self.resolve_expr(rhs);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.resolve_expr(cond);
                self.resolve_block(then_block);
                if let Some(else_branch) = else_block {
                    match else_branch {
                        crate::ast::ElseBranch::ElseIf(if_stmt) => self.resolve_stmt(if_stmt),
                        crate::ast::ElseBranch::Else(block) => self.resolve_block(block),
                    }
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.resolve_expr(scrutinee);
                for arm in arms {
                    if let crate::ast::PatternKind::Variant { name, .. } = &arm.pattern.kind
                        && let Some(canonical) = self.resolve_constructor(name, &arm.pattern.span)
                        && canonical != *name
                    {
                        self.qualifications.record_pattern(&arm.pattern, canonical);
                    }
                    self.symbols.enter_scope();
                    for bound in arm.pattern.kind.bound_names() {
                        let symbol = Symbol {
                            name: bound.to_string(),
                            kind: SymbolKind::Variable,
                            ty: TypeExpr::Void, // refined by the type checker
                            span: arm.pattern.span.clone(),
                        };
                        if let Err(sym) = self.symbols.define(symbol) {
                            self.error_redefinition(&sym.name, &sym.span);
                        }
                    }
                    for stmt in &arm.body.stmts {
                        self.resolve_stmt(stmt);
                    }
                    self.symbols.exit_scope();
                }
            }
            Stmt::IfLet {
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span,
                ..
            } => {
                self.resolve_expr(expr);

                // The bound variable is only in scope in the then block
                // (and `else err(e)`'s in the else block).
                let branches = [
                    (Some(name), Some(then_block)),
                    (else_name.as_ref(), else_block.as_ref()),
                ];
                for (bound, block) in branches {
                    let Some(block) = block else { continue };
                    self.symbols.enter_scope();
                    if let Some(bound) = bound {
                        // We don't know the exact type yet - type checker will figure it out
                        let symbol = Symbol {
                            name: bound.clone(),
                            kind: SymbolKind::Variable,
                            ty: TypeExpr::Void, // Placeholder, will be refined by type checker
                            span: span.clone(),
                        };
                        let _ = self.symbols.define(symbol);
                    }
                    for stmt in &block.stmts {
                        self.resolve_stmt(stmt);
                    }
                    self.symbols.exit_scope();
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.resolve_expr(cond);
                for inv in invariants {
                    self.resolve_spec_expr(inv, ContractKind::Invariant);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.resolve_spec_expr(inv, ContractKind::Decreases);
                }
                self.resolve_block(body);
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
                // For loop has its own scope for the init variable
                self.symbols.enter_scope();

                if let Some(init) = init {
                    match init {
                        crate::ast::ForInit::Let { name, ty, init } => {
                            self.resolve_expr(init);
                            self.resolve_type(ty);
                            let symbol = Symbol {
                                name: name.clone(),
                                kind: SymbolKind::Variable,
                                ty: ty.clone(),
                                span: 0..0, // No specific span for for-init
                            };
                            let _ = self.symbols.define(symbol);
                        }
                        crate::ast::ForInit::Assign { lhs, rhs } => {
                            self.resolve_expr(lhs);
                            self.resolve_expr(rhs);
                        }
                        crate::ast::ForInit::Call(expr) => {
                            self.resolve_expr(expr);
                        }
                    }
                }

                if let Some(cond) = cond {
                    self.resolve_expr(cond);
                }

                if let Some(step) = step {
                    match step {
                        crate::ast::ForStep::Assign { lhs, rhs } => {
                            self.resolve_expr(lhs);
                            self.resolve_expr(rhs);
                        }
                        crate::ast::ForStep::Call(expr) => {
                            self.resolve_expr(expr);
                        }
                    }
                }

                // Invariants see the loop variable.
                for inv in invariants {
                    self.resolve_spec_expr(inv, ContractKind::Invariant);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.resolve_spec_expr(inv, ContractKind::Decreases);
                }

                // Body is nested inside the for scope
                for stmt in &body.stmts {
                    self.resolve_stmt(stmt);
                }

                self.symbols.exit_scope();
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.resolve_expr(expr);
                for case in cases {
                    self.resolve_const_expr(&case.value);
                    for stmt in &case.stmts {
                        self.resolve_stmt(stmt);
                    }
                }
                if let Some(default_stmts) = default {
                    for stmt in default_stmts {
                        self.resolve_stmt(stmt);
                    }
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.resolve_expr(value);
                }
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Defer { body, .. } => {
                self.resolve_block(body);
            }
            Stmt::Expr { expr, .. } => {
                self.resolve_expr(expr);
            }
            Stmt::Discard { expr, .. } => {
                self.resolve_expr(expr);
            }
            Stmt::Unsafe { body, .. } => {
                self.resolve_block(body);
            }
            Stmt::Block(block) => {
                self.resolve_block(block);
            }
            Stmt::Assert { cond, span } => {
                self.hoist_assert_calls(cond, span);
                self.resolve_spec_expr(cond, ContractKind::Assert)
            }
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => {
                self.resolve_spec_expr(init, ContractKind::Ghost);
                self.resolve_type(ty);
                let symbol = Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    ty: ty.clone(),
                    span: span.clone(),
                };
                if let Err(sym) = self.symbols.define(symbol) {
                    self.error_redefinition(&sym.name, &sym.span);
                }
            }
        }
    }

    /// Resolve a pattern, variant test or struct literal like an identifier.
    /// The type checker checks that the item has the expected kind.
    fn resolve_constructor(&mut self, name: &str, span: &Span) -> Option<String> {
        let found = if name.contains("::") {
            self.resolve_path(name)
                .map(|(scope, sym)| (scope, sym.name))
        } else {
            self.symbols
                .lookup_with_scope(name)
                .map(|(scope, sym)| (scope, sym.name.clone()))
        };
        match found {
            None => {
                self.error_undefined(name, span);
                None
            }
            Some((scope, leaf)) => {
                if self.check_ambiguous(scope, &leaf, span) {
                    return None;
                }
                let canonical = self.canonical_of(scope, &leaf).cloned()?;
                self.check_private_at(scope, &leaf, &canonical, span);
                Some(canonical)
            }
        }
    }

    fn resolve_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. } => {}

            Expr::Ident { name, span } => {
                // Qualified path like `vec::len`: walk the `::`
                // segments through nested module scopes and verify
                // the leaf exists. Falls back to flat lookup for
                // bare identifiers.
                let found = if name.contains("::") {
                    self.resolve_path(name)
                        .map(|(scope, sym)| (scope, sym.name))
                } else {
                    self.symbols
                        .lookup_with_scope(name)
                        .map(|(scope, sym)| (scope, sym.name.clone()))
                };
                match found {
                    None => self.error_undefined(name, span),
                    Some((scope, leaf)) => {
                        if !self.check_ambiguous(scope, &leaf, span)
                            && let Some(canonical) = self.canonical_of(scope, &leaf).cloned()
                        {
                            self.check_private_at(scope, &leaf, &canonical, span);
                            if canonical != *name {
                                self.qualifications.record_expr(expr, canonical);
                            }
                        }
                    }
                }
            }

            Expr::Binary { lhs, rhs, .. } => {
                self.resolve_expr(lhs);
                self.resolve_expr(rhs);
            }
            Expr::Unary { operand, .. } => {
                self.resolve_expr(operand);
            }
            Expr::Paren { inner, .. } => {
                self.resolve_expr(inner);
            }
            Expr::Call { callee, args, .. } => {
                self.resolve_expr(callee);
                for arg in args {
                    self.resolve_expr(arg);
                }
            }
            Expr::Field { base, .. } => {
                self.resolve_expr(base);
                // Field name resolution is done during type checking
            }
            Expr::AddrM { operand, .. } | Expr::Addr { operand, .. } => {
                self.resolve_expr(operand);
            }
            Expr::Deref { operand, .. } => {
                self.resolve_expr(operand);
            }
            Expr::At { base, index, .. } => {
                self.resolve_expr(base);
                self.resolve_expr(index);
            }
            Expr::Cast { ty, expr, .. } => {
                self.resolve_type(ty);
                self.resolve_expr(expr);
            }
            Expr::SizeOf { ty, .. } => {
                self.resolve_type(ty);
            }
            Expr::None { ty, .. } | Expr::Null { ty, .. } => {
                self.resolve_type(ty);
            }
            Expr::Some { value, .. } => {
                self.resolve_expr(value);
            }
            Expr::Ok { value, .. } => {
                self.resolve_expr(value);
            }
            Expr::Err { value, .. } => {
                self.resolve_expr(value);
            }
            Expr::Is { value, .. } => {
                self.resolve_expr(value);
            }
            Expr::IsVariant {
                value,
                variant,
                span,
            } => {
                self.resolve_expr(value);
                if let Some(canonical) = self.resolve_constructor(variant, span)
                    && canonical != *variant
                {
                    self.qualifications.record_expr(expr, canonical);
                }
            }
            Expr::FloatFn { value, .. } => self.resolve_expr(value),
            Expr::UnwrapOr { value, default, .. } => {
                self.resolve_expr(value);
                self.resolve_expr(default);
            }
            Expr::IntFn { op, args, .. } => {
                if let crate::ast::IntFn::BitCast(ty) = op {
                    self.resolve_type(ty);
                }
                for a in args {
                    self.resolve_expr(a);
                }
            }
            Expr::StructLit { name, fields, span } => {
                if let Some(canonical) = self.resolve_constructor(name, span)
                    && canonical != *name
                {
                    self.qualifications.record_expr(expr, canonical);
                }
                for field in fields {
                    self.resolve_expr(&field.value);
                }
            }
            // Lifted by desugar before resolve runs.
            Expr::Closure { .. } => {
                unreachable!("Closure should have been lifted by desugar before resolve")
            }
            Expr::ArrayLit { elems, count, .. } => {
                for x in elems {
                    self.resolve_expr(x);
                }
                if let Some(n) = count {
                    self.resolve_const_expr(n);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.resolve_expr(base);
                self.resolve_expr(lo);
                self.resolve_expr(hi);
            }
            Expr::Quant {
                kind,
                var,
                var_span,
                lo,
                hi,
                body,
                span,
            } => self.resolve_quant(*kind, var, var_span, lo, hi, body, span),
        }
    }

    /// `forall(i in lo..hi, body)` / `exists(..)` (RFC 0012): only in a
    /// contract clause, `@assert` or `@invariant`, and its variable may
    /// not shadow a variable or constant in scope (or `result`), so every
    /// later pass can treat it as a plain name.
    #[allow(clippy::too_many_arguments)]
    fn resolve_quant(
        &mut self,
        kind: crate::ast::QuantKind,
        var: &str,
        var_span: &Span,
        lo: &Expr,
        hi: &Expr,
        body: &Expr,
        span: &Span,
    ) {
        let word = kind.keyword();
        match self.in_contract {
            Some(
                ContractKind::Requires
                | ContractKind::Ensures
                | ContractKind::Assert
                | ContractKind::Invariant
                | ContractKind::Pred,
            ) => {}
            Some(other) => {
                self.errors.push(CompileError::resolve_with_hint(
                    format!("`{word}(...)` is not allowed in {}", other.annotation()),
                    span.clone(),
                    self.source,
                    "bounded quantifiers are allowed in @requires, @ensures, @assert and                      @invariant (RFC 0012)",
                ));
                return;
            }
            None => {
                self.errors.push(CompileError::resolve_with_hint(
                    format!("`{word}(...)` is only allowed in a specification"),
                    span.clone(),
                    self.source,
                    "a bounded quantifier is a specification, checked by a loop at runtime:                      use it in @requires, @ensures, @assert or @invariant, and write the                      loop yourself in code",
                ));
                return;
            }
        }
        self.resolve_expr(lo);
        self.resolve_expr(hi);
        let shadows = var == "result"
            || var == "self"
            || self
                .symbols
                .lookup(var)
                .is_some_and(|s| matches!(s.kind, SymbolKind::Variable | SymbolKind::Constant));
        if shadows {
            self.errors.push(CompileError::resolve_with_hint(
                format!("the variable `{var}` of `{word}(...)` shadows a name in scope"),
                var_span.clone(),
                self.source,
                "give the quantified variable a name of its own, such as `k`",
            ));
            return;
        }
        self.symbols.enter_scope();
        let _ = self.symbols.define(Symbol {
            name: var.to_string(),
            kind: SymbolKind::Variable,
            ty: TypeExpr::Primitive(crate::ast::PrimitiveType::Usize),
            span: var_span.clone(),
        });
        let kind_now = self.in_contract.expect("in a specification");
        if self.check_contract_expr(body, kind_now) {
            self.resolve_expr(body);
        }
        self.symbols.exit_scope();
    }

    fn resolve_const_expr(&mut self, expr: &ConstExpr) {
        match expr {
            ConstExpr::IntLit(_)
            | ConstExpr::FloatLit(_)
            | ConstExpr::BoolLit(_)
            | ConstExpr::CStr(_)
            | ConstExpr::Bytes(_)
            | ConstExpr::Embed(_) => {}

            ConstExpr::Ident(name) => {
                // Const expressions can reference other constants
                if let Some((scope, sym)) = self.symbols.lookup_with_scope(name) {
                    if sym.kind == SymbolKind::Constant
                        && let Some(canonical) = self.canonical_of(scope, name)
                        && canonical != name
                    {
                        let canonical = canonical.clone();
                        self.qualifications.record_const(expr, canonical);
                    }
                    if sym.kind != SymbolKind::Constant {
                        self.errors.push(CompileError::resolve(
                            format!("'{}' is not a constant", name),
                            0..0,
                            self.source,
                        ));
                    }
                } else {
                    self.errors.push(CompileError::resolve(
                        format!("undefined constant '{}'", name),
                        0..0,
                        self.source,
                    ));
                }
            }

            ConstExpr::Binary { lhs, rhs, .. } => {
                self.resolve_const_expr(lhs);
                self.resolve_const_expr(rhs);
            }
            ConstExpr::Unary { operand, .. } => {
                self.resolve_const_expr(operand);
            }
            ConstExpr::Paren(inner) => {
                self.resolve_const_expr(inner);
            }
            ConstExpr::Cast { ty, expr } => {
                self.resolve_type(ty);
                self.resolve_const_expr(expr);
            }
            ConstExpr::Array { elems, count } => {
                for x in elems {
                    self.resolve_const_expr(x);
                }
                if let Some(n) = count {
                    self.resolve_const_expr(n);
                }
            }
        }
    }

    fn resolve_type(&mut self, ty: &TypeExpr) {
        match ty {
            TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => {}

            TypeExpr::Named(name) => {
                if let Some((scope, sym)) = self.symbols.lookup_with_scope(name) {
                    match sym.kind {
                        SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Opaque => {
                            if let Some(canonical) = self.canonical_of(scope, name)
                                && canonical != name
                            {
                                let canonical = canonical.clone();
                                self.qualifications.record_type(ty, canonical);
                            }
                        }
                        SymbolKind::TypeParam { .. } => {}
                        _ => {
                            self.errors.push(CompileError::resolve(
                                format!("'{}' is not a type", name),
                                0..0,
                                self.source,
                            ));
                        }
                    }
                } else {
                    self.errors.push(CompileError::resolve(
                        format!("undefined type '{}'", name),
                        0..0,
                        self.source,
                    ));
                }
            }

            // `Foo[i32, f64]` — recurse into each type arg. The generic-struct
            // case is reserved for the next slice; for now, NamedGeneric only
            // shows up in test fixtures and call-site type arguments (stage
            // 0.9 slice 4 monomorphization).
            TypeExpr::NamedGeneric(name, args) => {
                if let Some((scope, sym)) = self.symbols.lookup_with_scope(name) {
                    match sym.kind {
                        SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Opaque => {
                            if let Some(canonical) = self.canonical_of(scope, name)
                                && canonical != name
                            {
                                let canonical = canonical.clone();
                                self.qualifications.record_type(ty, canonical);
                            }
                        }
                        SymbolKind::TypeParam { .. } => {}
                        _ => {
                            self.errors.push(CompileError::resolve(
                                format!("'{}' is not a type", name),
                                0..0,
                                self.source,
                            ));
                        }
                    }
                } else {
                    self.errors.push(CompileError::resolve(
                        format!("undefined type '{}'", name),
                        0..0,
                        self.source,
                    ));
                }
                for arg in args {
                    self.resolve_type(arg);
                }
            }

            TypeExpr::Ref(inner)
            | TypeExpr::Mref(inner)
            | TypeExpr::Raw(inner)
            | TypeExpr::Rawm(inner)
            | TypeExpr::Own(inner)
            | TypeExpr::Slice(inner)
            | TypeExpr::Opt(inner)
            | TypeExpr::Untrusted(inner) => {
                self.resolve_type(inner);
            }

            TypeExpr::Arr(elem, _size) => {
                self.resolve_type(elem);
                // Size is a const expr, but typically just a literal
            }

            TypeExpr::Res(ok, err) => {
                self.resolve_type(ok);
                self.resolve_type(err);
            }

            TypeExpr::Fn { params, ret, .. } => {
                for param in params {
                    self.resolve_type(param);
                }
                self.resolve_type(ret);
            }
        }
    }

    /// Resolve a `::`-qualified path against the symbol table, walking
    /// from the root scope through each module segment. Returns the
    /// final symbol when the full path resolves to a defined name,
    /// or `None` otherwise.
    /// The scope the final symbol was found in is returned with it.
    fn resolve_path(&self, name: &str) -> Option<(usize, Symbol)> {
        let segments: Vec<&str> = name.split("::").collect();
        if segments.is_empty() {
            return None;
        }
        let (mut scope, sym) = self.symbols.lookup_with_scope(segments[0])?;
        let mut sym = sym.clone();
        for seg in &segments[1..] {
            match sym.kind {
                SymbolKind::Module { scope_id } => {
                    sym = self.symbols.lookup_in_scope(scope_id, seg)?.clone();
                    scope = scope_id;
                }
                _ => return None,
            }
        }
        Some((scope, sym))
    }

    // === Error helpers ===

    fn error_undefined(&mut self, name: &str, span: &Span) {
        // In a contract clause the scope is the function's parameters
        // (and `result`), so say so rather than suggest an import.
        if let Some(kind) = self.in_contract {
            let hint = match self.find_similar_name(name) {
                Some(similar) => format!("did you mean '{}'?", similar),
                None => kind.scope_hint().to_string(),
            };
            self.errors.push(CompileError::resolve_with_hint(
                format!("unknown name '{}' in {}", name, kind.annotation()),
                span.clone(),
                self.source,
                hint,
            ));
            return;
        }
        // H6: when the undefined name appears inside a closure-
        // lifted synthetic function (`__lambda_N`), the user almost
        // certainly tried to capture an outer variable. Surface a
        // concrete explanation pointing at v1.0's capture-free
        // restriction and the explicit workaround (pass the value
        // through an extra closure parameter), rather than the
        // generic "did you mean ...?" hint.
        let inside_lambda = self
            .current_fn_name
            .as_deref()
            .map(|n| n.starts_with("__lambda_"))
            .unwrap_or(false);
        if inside_lambda {
            self.errors.push(CompileError::resolve_with_hint(
                format!(
                    "undefined name '{}' — a closure can only refer to an outer \
                     `let` whose initialiser is a literal and that is never assigned",
                    name
                ),
                span.clone(),
                self.source,
                format!(
                    "either add '{}' as an explicit closure parameter and pass \
                     it at the call site, or inline the value directly. \
                     Capture-by-value support is on the v2.0 roadmap.",
                    name
                ),
            ));
            return;
        }

        // A bare module function or variant (most often a
        // prelude function such as `io::println`) just needs importing.
        let in_modules: Vec<String> = self
            .module_members
            .iter()
            .filter(|(_, f)| f == name)
            .map(|(m, f)| format!("{}::{}", m, f))
            .collect();
        // A variant: importing its enum imports it (since 1.6, #292).
        let variant_of = self
            .module_members
            .iter()
            .filter(|(_, f)| f == name)
            .find_map(|(m, f)| {
                self.module_variant_enums
                    .get(&(m.clone(), f.clone()))
                    .map(|e| (m.clone(), e.clone()))
            });
        let hint = if name == "NULL" {
            Some("write `null(raw(T))` for a null pointer to T, or `null(rawm(T))` for a mutable pointer".to_string())
        } else if let Some((module, item)) = name.rsplit_once("::") {
            match self.resolve_path(module).map(|(_, s)| s.kind) {
                Some(SymbolKind::Variable)
                    if self
                        .symbols
                        .lookup_in_scope(0, module)
                        .is_some_and(|s| matches!(s.kind, SymbolKind::Module { .. })) =>
                {
                    Some(format!(
                        "the local `{module}` shadows the module `{module}`. Rename the local to use `{name}`"
                    ))
                }
                Some(SymbolKind::Module { scope_id }) => self.member_hint(module, item, scope_id),
                None if !module.contains("::") => self.module_hint(module),
                _ => None,
            }
        } else if name == "len" {
            Some(
                "a slice's length is the field `s.len`; a `Vec`'s is `vec::len(addr(v))` \
                 (or `v.len`)"
                    .to_string(),
            )
        } else if name == "result" {
            Some(
                "`result` names the return value only inside `@ensures(...)`; in the body, \
                 `return` the value"
                    .to_string(),
            )
        } else if name == "assert" {
            // C's `assert(x)` (an agent's test, benchmarks/agent-tasks-hard)
            // was answered with "did you mean 'hashset'?".
            Some(
                "fastC's assertion is the statement `@assert(x == 1);` (no call inside: bind it \
                 first, `let r = f(2);` then `@assert(r == 4);`); in a test it fails the test"
                    .to_string(),
            )
        } else if name == "null" {
            // `null(T)` is parsed only when T starts with a type keyword
            // (#176); `null(FILE)` reaches here as a call.
            Some(
                "`null` takes a raw pointer type: `null(raw(T))` or `null(rawm(T))`, \
                 e.g. `null(rawm(FILE))`"
                    .to_string(),
            )
        } else if let Some((module, enum_name)) = &variant_of {
            let path = format!("{module}::{name}");
            let mut h = format!(
                "'{name}' is a variant of `{module}::{enum_name}`: import the enum with \
                 `use {module}::{enum_name};` (it brings the variants), or write `{path}`"
            );
            let others: Vec<&str> = in_modules
                .iter()
                .filter(|m| **m != path)
                .map(String::as_str)
                .collect();
            if !others.is_empty() {
                h.push_str(&format!(" (also found: {})", others.join(", ")));
            }
            Some(h)
        } else if let Some(first) = in_modules.first() {
            let mut h = format!(
                "'{}' is defined in a module: add `use {};` at the top of the file, \
                 or call it as `{}(...)`",
                name, first, first
            );
            if in_modules.len() > 1 {
                h.push_str(&format!(" (also found: {})", in_modules[1..].join(", ")));
            }
            Some(h)
        } else if matches!(name, "printf" | "puts" | "print" | "fprintf") {
            Some(
                "print with `io::println(cstr(\"text\"))`, `io::print_int(n)`, \
                 `io::print_i64(n)` or `io::print_str(addr(s))`; there are no format strings"
                    .to_string(),
            )
        } else {
            // Try to find a similar name to suggest, then a similar
            // module function or variant (`pritnln` -> `io::println`).
            self.find_similar_name(name)
                .map(|similar| format!("did you mean '{}'?", similar))
                .or_else(|| {
                    self.module_members
                        .iter()
                        .map(|(m, f)| (Self::edit_distance(name, f), m, f))
                        .filter(|(d, _, _)| *d <= 2 && *d < name.len())
                        .min()
                        .map(|(_, m, f)| format!("did you mean `{m}::{f}`?"))
                })
        };

        if let Some(hint) = hint {
            self.errors.push(CompileError::resolve_with_hint(
                format!("undefined name '{}'", name),
                span.clone(),
                self.source,
                hint,
            ));
        } else {
            self.errors.push(CompileError::resolve(
                format!("undefined name '{}'", name),
                span.clone(),
                self.source,
            ));
        }
    }

    fn error_redefinition(&mut self, name: &str, span: &Span) {
        self.errors.push(CompileError::resolve(
            format!("redefinition of '{}'", name),
            span.clone(),
            self.source,
        ));
    }

    /// Find a similar name in the symbol table (for "did you mean" hints)
    fn find_similar_name(&self, target: &str) -> Option<String> {
        let all_names = self.symbols.all_names();
        let mut best_match: Option<(String, usize)> = None;

        for name in all_names {
            let dist = Self::edit_distance(target, &name);
            // Only suggest if the edit distance is reasonable (e.g., <= 3)
            // and the name is somewhat similar in length
            if dist <= 3 && dist < target.len() {
                match &best_match {
                    None => best_match = Some((name, dist)),
                    Some((_, best_dist)) if dist < *best_dist => best_match = Some((name, dist)),
                    _ => {}
                }
            }
        }

        best_match.map(|(name, _)| name)
    }

    /// Calculate Levenshtein edit distance between two strings
    pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
        let a_len = a.len();
        let b_len = b.len();

        if a_len == 0 {
            return b_len;
        }
        if b_len == 0 {
            return a_len;
        }

        let a_chars: Vec<char> = a.chars().collect();
        let b_chars: Vec<char> = b.chars().collect();

        let mut prev_row: Vec<usize> = (0..=b_len).collect();
        let mut curr_row: Vec<usize> = vec![0; b_len + 1];

        for (i, a_char) in a_chars.iter().enumerate().take(a_len) {
            curr_row[0] = i + 1;

            for j in 0..b_len {
                let cost = if *a_char == b_chars[j] { 0 } else { 1 };
                curr_row[j + 1] = (prev_row[j + 1] + 1)
                    .min(curr_row[j] + 1)
                    .min(prev_row[j] + cost);
            }

            std::mem::swap(&mut prev_row, &mut curr_row);
        }

        prev_row[b_len]
    }
}

impl Default for Resolver<'_> {
    fn default() -> Self {
        Self::new("")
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

    #[test]
    fn test_undefined_variable() {
        check_error("fn foo() -> i32 { return x; }", "undefined name 'x'");
    }

    #[test]
    fn test_undefined_function() {
        check_error("fn foo() -> i32 { return bar(); }", "undefined name 'bar'");
    }

    /// #389: a misspelt function of a module suggests the closest
    /// function of that module, and a far name gets no suggestion.
    #[test]
    fn test_undefined_module_function_suggests_closest() {
        check_error(
            "fn f() { io::printn(cstr(\"x\")); }",
            "did you mean `io::println`?",
        );
        check_error(
            "fn f() { discard(vec::lenn(1)); }",
            "did you mean `vec::len`?",
        );
        check_error(
            "mod m { pub fn helper() -> i32 { return 1; } } fn f() { discard(m::helpr()); }",
            "did you mean `m::helper`?",
        );
        let result = compile("fn f() { io::zzzzzz(cstr(\"x\")); }", "test.fc");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(err_msg.contains("undefined name 'io::zzzzzz'"));
        assert!(!err_msg.contains("did you mean"));
    }

    #[test]
    fn test_redefinition_variable() {
        check_error(
            "fn foo() -> i32 { let x: i32 = 1; let x: i32 = 2; return x; }",
            "redefinition of 'x'",
        );
    }

    #[test]
    fn test_redefinition_function() {
        check_error(
            "fn foo() -> void {} fn foo() -> void {}",
            "redefinition of 'foo'",
        );
    }

    #[test]
    fn test_undefined_type() {
        check_error("fn foo(x: Foo) -> void {}", "undefined type 'Foo'");
    }

    #[test]
    fn test_variable_used_before_declaration() {
        check_error(
            "fn foo() -> i32 { let y: i32 = x; let x: i32 = 1; return y; }",
            "undefined name 'x'",
        );
    }

    #[test]
    fn test_parameter_in_scope() {
        check_ok("fn foo(x: i32) -> i32 { return x; }");
    }

    #[test]
    fn test_nested_scope() {
        check_ok("fn foo() -> i32 { let x: i32 = 1; { let y: i32 = x; return y; } }");
    }

    #[test]
    fn test_inner_scope_variable_not_visible() {
        check_error(
            "fn foo() -> i32 { { let x: i32 = 1; } return x; }",
            "undefined name 'x'",
        );
    }

    #[test]
    fn test_function_forward_reference() {
        // Functions should be able to call other functions declared later
        check_ok("fn foo() -> i32 { return bar(); } fn bar() -> i32 { return 1; }");
    }

    // === Module tests ===

    #[test]
    fn test_module_creates_scope() {
        // Items inside a module should not be visible in the parent scope without `use`
        check_error(
            "mod utils { fn helper() -> i32 { return 42; } } fn main() -> i32 { return helper(); }",
            "undefined name 'helper'",
        );
    }

    #[test]
    fn test_use_single_import() {
        check_ok(
            "mod utils { pub fn helper() -> i32 { return 42; } } use utils::helper; fn main() -> i32 { return helper(); }",
        );
    }

    #[test]
    fn test_use_multiple_imports() {
        check_ok(
            "mod utils { pub fn helper() -> i32 { return 42; } pub fn other() -> i32 { return 1; } } use utils::{helper, other}; fn main() -> i32 { return helper(); }",
        );
    }

    #[test]
    fn test_use_glob_import() {
        check_ok(
            "mod utils { pub fn helper() -> i32 { return 42; } } use utils::*; fn main() -> i32 { return helper(); }",
        );
    }

    #[test]
    fn test_use_nonexistent_module() {
        check_error(
            "use nonexistent::foo; fn main() -> i32 { return 0; }",
            "module 'nonexistent' not found",
        );
    }

    #[test]
    fn test_use_nonexistent_item() {
        check_error(
            "mod utils { fn helper() -> i32 { return 42; } } use utils::nonexistent; fn main() -> i32 { return 0; }",
            "'nonexistent' not found in module",
        );
    }

    #[test]
    fn test_nested_modules() {
        check_ok(
            "mod a { mod b { pub fn f() -> i32 { return 1; } } use b::f; } use a::f; fn main() -> i32 { return f(); }",
        );
    }

    // ---- module privacy (#45) ----

    #[test]
    fn private_fn_not_callable_by_path_from_outside() {
        check_error(
            "mod utils { fn helper() -> i32 { return 42; } } fn main() -> i32 { return utils::helper(); }",
            "function 'helper' is private to module 'utils'",
        );
    }

    #[test]
    fn private_fn_not_importable() {
        check_error(
            "mod utils { fn helper() -> i32 { return 42; } } use utils::helper; fn main() -> i32 { return helper(); }",
            "function 'helper' is private to module 'utils'",
        );
        check_error(
            "mod utils { pub fn a() -> i32 { return 1; } fn helper() -> i32 { return 42; } } use utils::{a, helper}; fn main() -> i32 { return a(); }",
            "function 'helper' is private to module 'utils'",
        );
    }

    #[test]
    fn glob_import_skips_private_fns() {
        check_error(
            "mod utils { fn helper() -> i32 { return 42; } } use utils::*; fn main() -> i32 { return helper(); }",
            "undefined name 'helper'",
        );
    }

    #[test]
    fn private_fn_visible_inside_its_module_and_nested_modules() {
        check_ok(
            "mod utils { fn helper() -> i32 { return 42; } pub fn api() -> i32 { return helper(); } \
             mod inner { pub fn deep() -> i32 { return utils::helper(); } } } \
             fn main() -> i32 { return (utils::api() + utils::inner::deep()); }",
        );
    }

    // ---- extern functions in a module are private to it (#177) ----

    #[test]
    fn extern_fn_in_mod_not_callable_by_path_from_outside() {
        check_error(
            "mod m { extern \"C\" { unsafe fn strlen(s: raw(u8)) -> usize; } } \
             fn main() -> i32 { unsafe { return cast(i32, m::strlen(cstr(\"a\"))); } }",
            "extern function 'strlen' is private to module 'm'",
        );
    }

    #[test]
    fn extern_fn_in_mod_not_importable() {
        check_error(
            "mod m { extern \"C\" { unsafe fn strlen(s: raw(u8)) -> usize; } } use m::strlen; \
             fn main() -> i32 { return 0; }",
            "extern function 'strlen' is private to module 'm'",
        );
        // A glob import skips it, so the bare name is undefined.
        check_error(
            "mod m { extern \"C\" { unsafe fn strlen(s: raw(u8)) -> usize; } } use m::*; \
             fn main() -> i32 { unsafe { return cast(i32, strlen(cstr(\"a\"))); } }",
            "undefined name 'strlen'",
        );
    }

    #[test]
    fn extern_fn_in_mod_visible_inside_it_and_nested_modules() {
        check_ok(
            "mod m { extern \"C\" { unsafe fn strlen(s: raw(u8)) -> usize; } \
             pub fn len() -> usize { unsafe { return strlen(cstr(\"ab\")); } } \
             mod inner { pub fn deep() -> usize { unsafe { return m::strlen(cstr(\"a\")); } } } } \
             extern \"C\" { unsafe fn abs(x: i32) -> i32; } \
             fn main() -> i32 { unsafe { return cast(i32, (m::len() + m::inner::deep())) + abs(0); } }",
        );
    }

    #[test]
    fn private_fn_of_nested_module_hidden_from_parent() {
        check_error(
            "mod a { mod b { fn f() -> i32 { return 1; } } pub fn g() -> i32 { return b::f(); } } fn main() -> i32 { return a::g(); }",
            "function 'f' is private to module 'a::b'",
        );
    }

    #[test]
    fn root_fns_are_visible_from_modules() {
        check_ok(
            "fn helper() -> i32 { return 1; } mod m { pub fn f() -> i32 { return helper(); } } fn main() -> i32 { return m::f(); }",
        );
    }
}
