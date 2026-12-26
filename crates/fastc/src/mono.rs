//! Monomorphization pass.
//!
//! Runs between typecheck and lower. Walks the AST collecting every call to
//! a generic function, infers concrete type arguments from the actual call
//! arguments, deduplicates by `(fn_name, [type_args])` tuple, and emits a
//! specialized non-generic copy per instantiation. Generic-fn declarations
//! are removed from the output; call sites are rewritten to invoke the
//! mangled specialized name.
//!
//! Stage 0.9 v1 scope:
//!
//! - Generic *functions* only. Generic structs/enums are reserved for the
//!   next slice.
//! - No constraints (`T: Ord` etc) — those are stage 1.0 (traits).
//! - Type-argument inference only at call sites; no explicit `id[i32](x)`
//!   call-site syntax in v1.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Block, Case, ElseBranch, EnumDecl, Expr, FieldInit, File, FnDecl, ForInit, ForStep, Item,
    Param, PrimitiveType, Stmt, StructDecl, TypeExpr, TypeParam,
};
use crate::diag::CompileError;
use crate::resolve::SymbolTable;
use crate::typecheck::{substitute, unify_generic};

/// Run the monomorphization pass. Returns a new `File` with generic fns
/// replaced by their concrete instantiations and all generic call sites
/// rewritten to the mangled names.
///
/// Errors when a generic instantiation does not satisfy its declared trait
/// bounds — e.g. `fn max[T: Ord](...)` is called with `T = i32` but no
/// `impl Ord for i32` exists.
pub fn monomorphize(
    file: &File,
    symbols: &SymbolTable,
    source: &str,
) -> Result<File, CompileError> {
    monomorphize_with_instances(file, symbols, source).map(|(f, _)| f)
}

/// One specialisation [`monomorphize_with_instances`] emitted: its mangled
/// name, the mangled name of the generic function it copies (`vec__push`)
/// and the type arguments by type parameter.
pub type Instance = (String, String, HashMap<String, TypeExpr>);

/// [`monomorphize`], also returning every specialisation it emitted, so a
/// caller can give one the typechecker's types of its generic function
/// (`TypeTable::specialise`).
pub fn monomorphize_with_instances(
    file: &File,
    symbols: &SymbolTable,
    source: &str,
) -> Result<(File, Vec<Instance>), CompileError> {
    let mut ctx = MonoCtx::new(file, symbols, source);

    // Pass 1: collect every generic call reachable from non-generic
    // code, including non-generic functions nested inside `mod` bodies
    // (the stdlib `mod str` is the canonical case — its concrete
    // wrapper functions call into generic `vec::*` and need to drive
    // T-inference even though the str fns themselves aren't generic).
    //
    // A proof that elides unchanged modules (RFC 0015 phase 2): an elided
    // body is blank, so the instantiations it asks for come from its
    // record, and those of every body collected for a record are noted.
    fn collect_recursive(
        ctx: &mut MonoCtx<'_>,
        items: &[Item],
        elision: Option<&crate::db::units::Elision>,
    ) {
        for item in items {
            match item {
                Item::Fn(f) if f.generics.is_empty() => {
                    let start = f.span.start;
                    if let Some(p) = elision
                        .and_then(|e| e.get(start))
                        .and_then(|e| e.prove.as_ref())
                    {
                        for (name, type_args) in &p.instances {
                            ctx.instantiate(name, type_args);
                        }
                        continue;
                    }
                    let noting = elision.filter(|e| e.collects(start));
                    // A warm check blanks unchanged bodies. There are no
                    // calls to discover and no need to copy the constants.
                    if f.body.stmts.is_empty() {
                        if let Some(e) = noting {
                            e.note_instances(start, Vec::new());
                        }
                        continue;
                    }
                    if noting.is_some() {
                        ctx.requests = Some(Vec::new());
                    }
                    let mut env: HashMap<String, TypeExpr> = ctx.consts.clone();
                    for p in &f.params {
                        env.insert(p.name.clone(), p.ty.clone());
                    }
                    ctx.collect_body(&f.body, &HashMap::new(), &mut env);
                    if let Some(e) = noting {
                        e.note_instances(start, ctx.requests.take().unwrap_or_default());
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        collect_recursive(ctx, body, elision);
                    }
                }
                _ => {}
            }
        }
    }
    let t_collect = crate::timing::scope("m_collect");
    let elision = crate::db::units::elision().filter(|e| e.proving());
    collect_recursive(&mut ctx, &file.items, elision.as_deref());

    // Pass 1b: transitive closure — a generic body may call further generics.
    while let Some((fn_name, type_args)) = ctx.worklist.pop() {
        if let Some(generic_fn) = pick_first_candidate(&ctx.generic_fns, &fn_name) {
            let subst = build_subst(&generic_fn.generics, &type_args);
            let mut env: HashMap<String, TypeExpr> = ctx.consts.clone();
            for p in &generic_fn.params {
                env.insert(p.name.clone(), substitute(&p.ty, &subst));
            }
            ctx.collect_body(&generic_fn.body, &subst, &mut env);
        }
    }

    drop(t_collect);
    let t_rewrite = crate::timing::scope("m_rewrite");
    // Pass 2: emit a new File. Non-generic items pass through with call
    // sites rewritten. Generic declarations are dropped; their
    // instantiations are appended in deterministic order. Mod bodies are
    // filtered the same way so generic fns inside the prelude's `mod math`
    // don't leak through to lower as literal-`T` declarations.
    let mut new_items: Vec<Item> = Vec::with_capacity(file.items.len());
    for item in &file.items {
        match item {
            Item::Fn(f) if !f.generics.is_empty() => {
                // Drop the generic declaration; instantiations follow.
            }
            Item::Fn(f) => {
                new_items.push(Item::Fn(rewrite_fn(f, &HashMap::new(), &ctx)));
            }
            Item::Mod(m) => {
                new_items.push(Item::Mod(strip_generic_fns_from_mod(m, &ctx)));
            }
            _ => new_items.push(item.clone()),
        }
    }

    // Deterministic emission order: by mangled name.
    // Collection has finished. Specialization reads the same tables and
    // appends diagnostics after those from rewriting non-generic bodies.
    let mut entries: Vec<_> = ctx.instantiations.iter().collect();
    entries.sort_unstable_by_key(|(name, _)| *name);
    let mut instances: Vec<Instance> = Vec::with_capacity(entries.len());
    for (mangled, (fn_name, type_args)) in entries {
        if let Some(generic_fn) = ctx.generic_fns.get(fn_name).and_then(|v| v.first()) {
            let subst = build_subst(&generic_fn.generics, type_args);
            // `all_fns` holds signatures only (#290), so the chosen
            // hasher's body comes from the file itself.
            let implementation = if fn_name == "hashmap::hm_hash"
                && generic_fn.span.start >= crate::diag::files::PRELUDE_BASE
            {
                ctx.hashmap_hasher(type_args)
                    .map(|path| find_fn(&file.items, path).expect("prelude hasher has a body"))
            } else {
                None
            };
            new_items.push(Item::Fn(specialize_fn(
                implementation.unwrap_or(generic_fn),
                mangled,
                &subst,
                &ctx,
            )));
            instances.push((mangled.clone(), fn_name.replace("::", "__"), subst));
        }
    }

    let mut errors = ctx.errors;
    errors.extend(ctx.rewrite_errors.into_inner());
    if !errors.is_empty() {
        return Err(CompileError::multiple(errors));
    }

    // Final pass: specialize generic structs and enums. Walk `new_items`,
    // mangle every `NamedGeneric(...)` type reference to `Named(<mangled>)`,
    // rewrite `Pair { ... }` struct-literal names and generic enum
    // variants (`Opt2_Some2(x)` -> `Opt2_i32_Some2(x)`, in patterns and
    // `is` too), drop the original generic declarations, and emit one
    // specialized declaration per instantiation.
    drop(t_rewrite);
    let _t = crate::timing::scope("m_struct");
    let generic_enums = collect_generic_enums(&file.items);
    run_struct_mono(
        File { items: new_items },
        &GenericTypes {
            structs: &ctx.generic_structs,
            enums: &generic_enums,
            collisions: Default::default(),
        },
        source,
    )
    .map(|f| (f, instances))
}

/// After monomorphization, name generic enum instances in the type
/// checker's expression types (`Opt2[i32]`) as the monomorphized program
/// does (`Opt2_i32`), so the verifier, which reads both, models a value of
/// one by its tag like any enum with payloads. Each instance `mono`
/// declares joins the table's enums with payloads, and its types that
/// hold a `rawm` pointer when a payload does. `pre_mono` is the program
/// before monomorphization.
pub fn remap_types(types: &mut crate::typecheck::TypeTable, pre_mono: &File, mono: &File) {
    let enums = collect_generic_enums(&pre_mono.items);
    if enums.is_empty() {
        return;
    }
    let no_structs = HashMap::new();
    let generics = GenericTypes {
        structs: &no_structs,
        enums: &enums,
        collisions: Default::default(),
    };
    let mut sink: HashMap<String, (String, Vec<TypeExpr>)> = HashMap::new();
    types.map_types(|t| mangle_type_refs(t, &generics, &mut sink));
    // The instances: top-level enums of `mono` the program didn't declare.
    let declared: HashSet<&str> = pre_mono
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(e) => Some(e.name.as_str()),
            _ => None,
        })
        .collect();
    let instances: Vec<&EnumDecl> = mono
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(e) if !declared.contains(e.name.as_str()) => Some(e),
            _ => None,
        })
        .collect();
    let data: HashSet<String> = instances
        .iter()
        .filter(|e| crate::typecheck::has_payload(e))
        .map(|e| e.name.clone())
        .collect();
    fn holds(t: &TypeExpr, set: &HashSet<String>, types: &crate::typecheck::TypeTable) -> bool {
        let h = |t: &TypeExpr| holds(t, set, types);
        match t {
            TypeExpr::Rawm(_) => true,
            TypeExpr::Ref(t)
            | TypeExpr::Mref(t)
            | TypeExpr::Raw(t)
            | TypeExpr::Own(t)
            | TypeExpr::Slice(t)
            | TypeExpr::Opt(t)
            | TypeExpr::Untrusted(t)
            | TypeExpr::Arr(t, _) => h(t),
            TypeExpr::Res(a, b) => h(a) || h(b),
            TypeExpr::NamedGeneric(n, args) => {
                set.contains(n) || types.holds_rawm(n) || args.iter().any(h)
            }
            TypeExpr::Fn { params, ret, .. } => params.iter().any(h) || h(ret),
            TypeExpr::Named(n) => set.contains(n) || types.holds_rawm(n),
            TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
        }
    }
    // To a fixpoint: an instance may hold another (`Opt2[Opt2[rawm(u8)]]`).
    let mut rawm: HashSet<String> = HashSet::new();
    loop {
        let before = rawm.len();
        for e in &instances {
            if !rawm.contains(&e.name)
                && e.variants
                    .iter()
                    .flat_map(|v| v.fields.iter().flatten())
                    .any(|t| holds(t, &rawm, types))
            {
                rawm.insert(e.name.clone());
            }
        }
        if rawm.len() == before {
            break;
        }
    }
    types.extend_type_sets(data, rawm);
}

/// Every generic enum declaration of `items` (modules included), by the
/// canonical name references to it use (`E`, `m::E`).
pub(crate) fn collect_generic_enums(items: &[Item]) -> HashMap<String, EnumDecl> {
    fn walk(items: &[Item], path: &mut Vec<String>, out: &mut HashMap<String, EnumDecl>) {
        for item in items {
            match item {
                Item::Enum(e) if !e.generics.is_empty() => {
                    let key = if path.is_empty() {
                        e.name.clone()
                    } else {
                        format!("{}::{}", path.join("::"), e.name)
                    };
                    out.insert(key, e.clone());
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = HashMap::new();
    walk(items, &mut Vec::new(), &mut out);
    out
}

/// Is `item` a generic struct or enum declaration (dropped by the type
/// pass, which emits its instantiations instead)?
fn is_generic_type_decl(item: &Item) -> bool {
    match item {
        Item::Struct(s) => !s.generics.is_empty(),
        Item::Enum(e) => !e.generics.is_empty(),
        _ => false,
    }
}

/// Post-fn-mono pass that specializes generic structs and enums. Walks
/// the file, collecting `NamedGeneric` instantiations into
/// `struct_insts`, rewriting every type, struct-literal name and generic
/// enum variant to the mangled concrete form, dropping the original
/// generic declarations, and appending one declaration per unique
/// instantiation (to a fixpoint: an instantiation's fields or payloads
/// may name further ones, `Tree[i32]` holding a `Vec[Tree[i32]]`).
fn run_struct_mono(
    file: File,
    generics: &GenericTypes<'_>,
    source: &str,
) -> Result<File, CompileError> {
    use crate::ast::Field;

    if generics.structs.is_empty() && generics.enums.is_empty() {
        return Ok(file);
    }

    let mut struct_insts: HashMap<String, (String, Vec<TypeExpr>)> = HashMap::new();
    // Every fn (specializations included) and struct, keyed as call
    // sites and literals name them, for typing struct-literal fields.
    let (mut structs, mut fns) = (HashMap::new(), HashMap::new());
    collect_items_recursive(
        &file.items,
        &[],
        &mut HashMap::new(),
        &mut HashMap::new(),
        &mut structs,
        &mut fns,
        &mut HashMap::new(),
    );
    let mut consts = HashMap::new();
    collect_const_types(&file.items, &[], &mut consts);
    let mut errors = Vec::new();
    let mut cx = StructCx {
        generics,
        struct_insts: &mut struct_insts,
        structs: &structs,
        fns: &fns,
        consts: &consts,
        errors: &mut errors,
        source,
    };

    // Pass A: collect instantiations and rewrite every type-bearing site.
    let rewritten: Vec<Item> = file
        .items
        .into_iter()
        .filter_map(|item| match item {
            item if is_generic_type_decl(&item) => None,
            Item::Fn(f) => Some(Item::Fn(rewrite_fn_struct_refs(f, &mut cx))),
            Item::Enum(e) => Some(Item::Enum(rewrite_enum_payload_refs(
                e,
                generics,
                cx.struct_insts,
            ))),
            Item::Struct(s) => Some(Item::Struct(rewrite_struct_field_refs(
                s,
                generics,
                cx.struct_insts,
            ))),
            Item::Mod(m) => Some(Item::Mod(rewrite_mod_struct_refs(m, &mut cx))),
            other => Some(other),
        })
        .collect();
    if !errors.is_empty() {
        return Err(CompileError::multiple(errors));
    }

    // Pass B: emit one specialized declaration per unique instantiation,
    // to a fixpoint (specializing may name new instantiations, which are
    // specialized in the next round). Generic enums recurse regularly
    // (checked by the type checker), and generic structs hold their own
    // parameters, so the set of instantiations is finite.
    let mut emitted: HashSet<String> = HashSet::new();
    let mut specialized: Vec<Item> = Vec::new();
    for rounds in 0.. {
        let mut round: Vec<(String, (String, Vec<TypeExpr>))> = struct_insts
            .iter()
            .filter(|(k, _)| !emitted.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if round.is_empty() {
            break;
        }
        round.sort_by(|a, b| a.0.cmp(&b.0));
        // A generic struct whose fields name itself with ever larger type
        // arguments (`struct S[T] { next: raw(S[opt(T)]) }`) has no
        // finite set of instantiations.
        if rounds == MAX_TYPE_ROUNDS {
            let (_, (name, args)) = &round[0];
            let span = generics
                .structs
                .get(name)
                .map(|d| d.span.clone())
                .or_else(|| generics.enums.get(name).map(|d| d.span.clone()))
                .unwrap_or(0..0);
            return Err(CompileError::type_error_with_hint(
                format!(
                    "`{}` needs instantiations without end (reached `{}` after {} levels)",
                    name.replace("__", "::"),
                    TypeExpr::NamedGeneric(name.clone(), args.clone()),
                    MAX_TYPE_ROUNDS
                ),
                span,
                source,
                "a generic type may refer to itself only with its own type parameters \
                 (`S[T]` inside `S[T]`)",
            ));
        }
        for (mangled, (orig_name, type_args)) in round {
            emitted.insert(mangled.clone());
            if let Some(decl) = generics.structs.get(&orig_name) {
                let subst = build_subst(&decl.generics, &type_args);
                let new_fields: Vec<Field> = decl
                    .fields
                    .iter()
                    .map(|f| {
                        let after_subst = substitute(&f.ty, &subst);
                        Field {
                            doc_comments: f.doc_comments.clone(),
                            name: f.name.clone(),
                            ty: mangle_type_refs(&after_subst, generics, &mut struct_insts),
                            span: f.span.clone(),
                        }
                    })
                    .collect();
                specialized.push(Item::Struct(StructDecl {
                    repr: decl.repr.clone(),
                    name: mangled,
                    generics: Vec::new(),
                    fields: new_fields,
                    span: decl.span.clone(),
                    doc_comments: decl.doc_comments.clone(),
                }));
            } else if let Some(decl) = generics.enums.get(&orig_name) {
                let mut inst = crate::typecheck::instantiate(decl, &type_args);
                inst.name = mangled;
                for v in &mut inst.variants {
                    for ty in v.fields.iter_mut().flatten() {
                        *ty = mangle_type_refs(ty, generics, &mut struct_insts);
                    }
                }
                specialized.push(Item::Enum(inst));
            }
        }
    }
    // Deterministic order whatever the rounds were: by mangled name.
    specialized.sort_by(|a, b| item_name(a).cmp(item_name(b)));

    // An instance's C name (and an enum instance's constructors) must not
    // be another's or a declared item's, or the C would define it twice.
    let span_of = |name: &str| {
        generics
            .structs
            .get(name)
            .map(|d| d.span.clone())
            .or_else(|| generics.enums.get(name).map(|d| d.span.clone()))
            .unwrap_or(0..0)
    };
    let mut clashes: Vec<(String, crate::ast::Span)> = generics
        .collisions
        .borrow()
        .iter()
        .map(|(m, a, b)| {
            let generic = b.split('[').next().unwrap_or(b).to_string();
            (
                format!("`{a}` and `{b}` are both named `{m}` in C"),
                span_of(&generic),
            )
        })
        .collect();
    let mut declared: HashSet<String> = HashSet::new();
    declared_c_names(&rewritten, &mut Vec::new(), &mut declared);
    for item in &specialized {
        let name = item_name(item);
        let mut names = vec![name.to_string()];
        if let Item::Enum(e) = item {
            names.extend(e.variants.iter().map(|v| format!("{}_{}", name, v.name)));
        }
        for n in names {
            if declared.contains(&n) {
                let span = match item {
                    Item::Struct(d) => d.span.clone(),
                    Item::Enum(d) => d.span.clone(),
                    _ => 0..0,
                };
                clashes.push((
                    format!(
                        "an instance of a generic type is named `{n}` in C, as is an item the \
                         program declares"
                    ),
                    span,
                ));
            }
        }
    }
    if !clashes.is_empty() {
        clashes.sort_by(|a, b| (a.1.start, &a.0).cmp(&(b.1.start, &b.0)));
        clashes.dedup();
        return Err(CompileError::multiple(
            clashes
                .into_iter()
                .map(|(c, span)| {
                    CompileError::type_error_with_hint(
                        c,
                        span,
                        source,
                        "rename the type (or the item) so the names differ; an instance of \
                         `G[A]` is named `G_A` in C",
                    )
                })
                .collect(),
        ));
    }

    // Emit specialized typedefs *before* the user's other items so any
    // non-generic struct that holds a specialized one as a field (e.g.
    // `struct Str { data: Vec[u8] }` -> `Str { Vec_u8 data; }`) sees its
    // dependency declared first; lowering then orders type definitions
    // topologically.
    let mut out_items: Vec<Item> = Vec::with_capacity(rewritten.len() + specialized.len());
    out_items.extend(specialized);
    out_items.extend(rewritten);
    Ok(File { items: out_items })
}

/// Rounds of nested instantiation the type pass makes before it reports
/// a generic type that expands without end.
const MAX_TYPE_ROUNDS: usize = 64;

/// The C names (module path joined by `__`) of every type, function,
/// constant and enum variant `items` declare.
fn declared_c_names(items: &[Item], path: &mut Vec<String>, out: &mut HashSet<String>) {
    let q = |path: &[String], n: &str| {
        if path.is_empty() {
            n.to_string()
        } else {
            format!("{}__{}", path.join("__"), n)
        }
    };
    for item in items {
        match item {
            Item::Fn(f) => {
                out.insert(q(path, &f.name));
            }
            Item::Struct(s) => {
                out.insert(q(path, &s.name));
            }
            Item::Enum(e) => {
                out.insert(q(path, &e.name));
                for v in &e.variants {
                    out.insert(q(path, &format!("{}_{}", e.name, v.name)));
                }
            }
            Item::Const(c) => {
                out.insert(q(path, &c.name));
            }
            Item::Opaque(o) => {
                out.insert(q(path, &o.name));
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    declared_c_names(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// The name of a specialized struct or enum.
fn item_name(item: &Item) -> &str {
    match item {
        Item::Struct(s) => &s.name,
        Item::Enum(e) => &e.name,
        _ => "",
    }
}

/// What the type of a name is, for [`approx_expr_type`].
trait TyEnv {
    fn ty(&self, name: &str) -> Option<&TypeExpr>;
}

impl TyEnv for HashMap<String, TypeExpr> {
    fn ty(&self, name: &str) -> Option<&TypeExpr> {
        self.get(name)
    }
}

/// The names in scope in the struct pass: the program's constants and
/// unit variants (shared, never copied), overlaid with the function's
/// parameters and locals (`None`: a local that hides a constant, of a
/// type not known). A scope saves and restores only the overlay, so a
/// function costs nothing per constant (#231: the pass visits every
/// function of the program on every build).
#[derive(Clone)]
struct ScopeEnv<'a> {
    consts: &'a HashMap<String, TypeExpr>,
    local: HashMap<String, Option<TypeExpr>>,
}

impl ScopeEnv<'_> {
    fn get(&self, name: &str) -> Option<&TypeExpr> {
        match self.local.get(name) {
            Some(t) => t.as_ref(),
            None => self.consts.get(name),
        }
    }

    fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn insert(&mut self, name: String, ty: TypeExpr) {
        self.local.insert(name, Some(ty));
    }

    fn remove(&mut self, name: &str) {
        self.local.insert(name.to_string(), None);
    }
}

impl TyEnv for ScopeEnv<'_> {
    fn ty(&self, name: &str) -> Option<&TypeExpr> {
        self.get(name)
    }
}

thread_local! {
    /// The generic struct and enum instances named while it is `Some`: by
    /// the function whose instances a build records (RFC 0015, #231).
    static TYPE_USES: std::cell::RefCell<Option<std::collections::BTreeSet<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// [`rewrite_fn_struct_refs_in`], and for a build that elides unchanged
/// modules (RFC 0015, #231): a blank body names no instance, so the
/// instances an elided body names come from its record, and those of a
/// body collected for a record are noted.
fn rewrite_fn_struct_refs(f: FnDecl, cx: &mut StructCx<'_>) -> FnDecl {
    let start = f.span.start;
    let elision = crate::db::units::elision();
    let noting = elision
        .as_ref()
        .filter(|e| e.collects_lowering(start))
        .cloned();
    if noting.is_some() {
        TYPE_USES.with(|u| *u.borrow_mut() = Some(Default::default()));
    }
    let out = rewrite_fn_struct_refs_in(f, cx);
    if let Some(e) = noting {
        let uses = TYPE_USES
            .with(|u| u.borrow_mut().take())
            .unwrap_or_default();
        let types = uses
            .into_iter()
            .filter_map(|m| cx.struct_insts.get(&m).map(|v| (m, v.clone())))
            .collect();
        e.note_types(start, types);
    }
    if let Some(l) = elision.and_then(|e| e.lowered(start)) {
        for (mangled, inst) in &l.types {
            match cx.struct_insts.get(mangled) {
                None => {
                    cx.struct_insts.insert(mangled.clone(), inst.clone());
                }
                Some(other) if other != inst => crate::db::units::mark_stale(),
                Some(_) => {}
            }
        }
    }
    out
}

/// Walk an FnDecl's type-bearing positions (params, return type, body type
/// annotations, and cast/struct-lit expressions) and mangle every generic
/// struct reference.
fn rewrite_fn_struct_refs_in(f: FnDecl, cx: &mut StructCx<'_>) -> FnDecl {
    let env = ScopeEnv {
        consts: cx.consts,
        local: f
            .params
            .iter()
            .map(|p| (p.name.clone(), Some(p.ty.clone())))
            .collect(),
    };
    let mut pass = StructPass {
        generics: cx.generics,
        struct_insts: &mut *cx.struct_insts,
        structs: cx.structs,
        fns: cx.fns,
        errors: &mut *cx.errors,
        source: cx.source,
        env,
        ret: f.return_type.clone(),
    };
    // Contract clauses name variants too (`@ensures(is(result, Opt2_Some2))`):
    // read with the parameters (and `result`) in scope.
    let requires = f.requires.into_iter().map(|e| pass.contract(e)).collect();
    let saved = pass.env.clone();
    pass.env.insert("result".to_string(), f.return_type.clone());
    let ensures = f.ensures.into_iter().map(|e| pass.contract(e)).collect();
    pass.env = saved;
    FnDecl {
        is_pub: f.is_pub,
        is_unsafe: f.is_unsafe,
        name: f.name,
        generics: f.generics,
        doc_comments: f.doc_comments,
        annotations: f.annotations,
        requires,
        ensures,
        params: f
            .params
            .into_iter()
            .map(|p| Param {
                name: p.name,
                ty: pass.ty(&p.ty),
                span: p.span,
            })
            .collect(),
        return_type: pass.ty(&f.return_type),
        body: pass.block(f.body),
        span: f.span,
        mem: f.mem,
        panics: f.panics,
        purity: f.purity,
        complexity: f.complexity,
        is_test: f.is_test,
        test_name: f.test_name.clone(),
        test_domains: f.test_domains.clone(),
        verify: f.verify,
        implements: f.implements.clone(),
        examples: f.examples.clone(),
        decreases: f.decreases.clone(),
    }
}

/// What the struct pass shares across the file.
struct StructCx<'a> {
    generics: &'a GenericTypes<'a>,
    struct_insts: &'a mut HashMap<String, (String, Vec<TypeExpr>)>,
    structs: &'a HashMap<String, StructDecl>,
    fns: &'a HashMap<String, FnDecl>,
    /// The type of every `const` and unit variant, by qualified name.
    consts: &'a HashMap<String, TypeExpr>,
    errors: &'a mut Vec<CompileError>,
    source: &'a str,
}

/// Mangle the generic struct references in a non-generic struct's field
/// types (`struct Str { data: Vec[u8] }` -> `Vec_u8`).
fn rewrite_struct_field_refs(
    s: StructDecl,
    generics: &GenericTypes<'_>,
    struct_insts: &mut HashMap<String, (String, Vec<TypeExpr>)>,
) -> StructDecl {
    StructDecl {
        repr: s.repr,
        name: s.name,
        generics: s.generics,
        fields: s
            .fields
            .into_iter()
            .map(|f| crate::ast::Field {
                name: f.name,
                ty: mangle_type_refs(&f.ty, generics, struct_insts),
                span: f.span,
                doc_comments: f.doc_comments,
            })
            .collect(),
        span: s.span,
        doc_comments: s.doc_comments,
    }
}

/// An enum's payload types with generic struct instances (`Vec[Expr]`)
/// mangled to their specializations (RFC 0011).
fn rewrite_enum_payload_refs(
    mut e: crate::ast::EnumDecl,
    generics: &GenericTypes<'_>,
    struct_insts: &mut HashMap<String, (String, Vec<TypeExpr>)>,
) -> crate::ast::EnumDecl {
    for v in &mut e.variants {
        for ty in v.fields.iter_mut().flatten() {
            *ty = mangle_type_refs(ty, generics, struct_insts);
        }
    }
    e
}

fn rewrite_mod_struct_refs(m: crate::ast::ModDecl, cx: &mut StructCx<'_>) -> crate::ast::ModDecl {
    crate::ast::ModDecl {
        is_pub: m.is_pub,
        name: m.name,
        body: m.body.map(|items| {
            items
                .into_iter()
                .filter_map(|item| match item {
                    item if is_generic_type_decl(&item) => None,
                    Item::Fn(f) => Some(Item::Fn(rewrite_fn_struct_refs(f, cx))),
                    Item::Enum(e) => Some(Item::Enum(rewrite_enum_payload_refs(
                        e,
                        cx.generics,
                        cx.struct_insts,
                    ))),
                    // A module's own structs need their generic field
                    // types (`Vec[u32]`) mangled too, or lowering sees an
                    // unknown generic and emits a `void` field.
                    Item::Struct(s) => Some(Item::Struct(rewrite_struct_field_refs(
                        s,
                        cx.generics,
                        cx.struct_insts,
                    ))),
                    Item::Mod(inner) => Some(Item::Mod(rewrite_mod_struct_refs(inner, cx))),
                    other => Some(other),
                })
                .collect()
        }),
        span: m.span,
        header: m.header,
        inline: m.inline,
    }
}

/// The struct pass over one fn: the types of the locals in scope, the
/// fn's return type and every fn and struct declaration, so a generic
/// struct literal's type arguments come from the type its context
/// expects or from its field values' types (#151), not only from
/// literal fields.
struct StructPass<'a> {
    generics: &'a GenericTypes<'a>,
    struct_insts: &'a mut HashMap<String, (String, Vec<TypeExpr>)>,
    structs: &'a HashMap<String, StructDecl>,
    fns: &'a HashMap<String, FnDecl>,
    errors: &'a mut Vec<CompileError>,
    source: &'a str,
    /// Locals in scope, with their declared (unmangled) types.
    env: ScopeEnv<'a>,
    /// The enclosing fn's declared return type.
    ret: TypeExpr,
}

impl StructPass<'_> {
    fn ty(&mut self, ty: &TypeExpr) -> TypeExpr {
        mangle_type_refs(ty, self.generics, self.struct_insts)
    }

    /// The type of `expr` (before rewriting), or `None` when unknown.
    fn approx(&self, expr: &Expr) -> Option<TypeExpr> {
        let ty = approx_expr_type(expr, &HashMap::new(), &self.env, self.structs, self.fns);
        if !matches!(ty, TypeExpr::Void) {
            return Some(ty);
        }
        // With no other operand to adapt to, a literal has its default
        // type, as in the typechecker (`(1 + 2)` is an `i32`).
        match expr {
            Expr::CStr { .. } => Some(TypeExpr::Raw(Box::new(TypeExpr::Primitive(
                PrimitiveType::U8,
            )))),
            Expr::Bytes { .. } => Some(TypeExpr::Slice(Box::new(TypeExpr::Primitive(
                PrimitiveType::U8,
            )))),
            Expr::Binary { lhs, .. } => self.approx(lhs),
            Expr::Unary { operand, .. } => self.approx(operand),
            Expr::Paren { inner, .. } => self.approx(inner),
            _ => None,
        }
    }

    fn block(&mut self, block: Block) -> Block {
        let saved = self.env.clone();
        let stmts = block.stmts.into_iter().map(|s| self.stmt(s)).collect();
        self.env = saved;
        Block {
            stmts,
            span: block.span,
        }
    }

    /// `block` with `name` bound to `ty` (dropped when unknown).
    fn block_binding(&mut self, block: Block, name: &str, ty: TypeExpr) -> Block {
        let saved = self.env.clone();
        if matches!(ty, TypeExpr::Void) {
            self.env.remove(name);
        } else {
            self.env.insert(name.to_string(), ty);
        }
        let block = self.block(block);
        self.env = saved;
        block
    }

    fn stmts(&mut self, stmts: Vec<Stmt>) -> Vec<Stmt> {
        let saved = self.env.clone();
        let out = stmts.into_iter().map(|s| self.stmt(s)).collect();
        self.env = saved;
        out
    }

    fn stmt(&mut self, stmt: Stmt) -> Stmt {
        match stmt {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => {
                let init = self.expr(init, Some(&ty));
                self.env.insert(name.clone(), ty.clone());
                Stmt::Let {
                    name,
                    ty: self.ty(&ty),
                    init,
                    span,
                }
            }
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => {
                let init = self.expr(init, Some(&ty));
                self.env.insert(name.clone(), ty.clone());
                Stmt::GhostLet {
                    name,
                    ty: self.ty(&ty),
                    init,
                    span,
                }
            }
            Stmt::Assign { lhs, rhs, span } => {
                let expected = self.approx(&lhs);
                Stmt::Assign {
                    lhs: self.expr(lhs, None),
                    rhs: self.expr(rhs, expected.as_ref()),
                    span,
                }
            }
            Stmt::Assert { cond, span } => Stmt::Assert {
                cond: self.expr(cond, None),
                span,
            },
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => Stmt::If {
                cond: self.expr(cond, None),
                then_block: self.block(then_block),
                else_block: else_block.map(|e| match e {
                    ElseBranch::ElseIf(s) => ElseBranch::ElseIf(Box::new(self.stmt(*s))),
                    ElseBranch::Else(b) => ElseBranch::Else(self.block(b)),
                }),
                span,
            },
            Stmt::Match {
                scrutinee,
                arms,
                if_let,
                span,
            } => {
                let scr_ty = self.approx(&scrutinee).unwrap_or(TypeExpr::Void);
                let scrutinee = self.expr(scrutinee, None);
                let arms = arms
                    .into_iter()
                    .map(|arm| {
                        let saved = self.env.clone();
                        for (n, t) in arm_binders(&arm.pattern, &scr_ty, self.fns) {
                            self.env.insert(n, t);
                        }
                        let body = self.block(arm.body);
                        self.env = saved;
                        let mut pattern = arm.pattern;
                        if let crate::ast::PatternKind::Variant { name, .. } = &mut pattern.kind {
                            *name = self.variant_at(name, &scr_ty, &pattern.span);
                        }
                        crate::ast::MatchArm {
                            pattern,
                            body,
                            span: arm.span,
                        }
                    })
                    .collect();
                Stmt::Match {
                    scrutinee,
                    arms,
                    if_let,
                    span,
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
                let (ty, else_ty) = if_let_binding_types(
                    pattern,
                    &expr,
                    &HashMap::new(),
                    &self.env,
                    self.structs,
                    self.fns,
                );
                let expr = self.expr(expr, None);
                let then_block = self.block_binding(then_block, &name, ty);
                let else_block = else_block.map(|b| match &else_name {
                    Some(n) => self.block_binding(b, n, else_ty.clone()),
                    None => self.block(b),
                });
                Stmt::IfLet {
                    pattern,
                    name,
                    else_name,
                    expr,
                    then_block,
                    else_block,
                    span,
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => Stmt::While {
                cond: self.expr(cond, None),
                body: self.block(body),
                invariants: invariants.into_iter().map(|e| self.expr(e, None)).collect(),
                decreases: decreases.map(|d| d.into_map(|e| self.expr(e, None))),
                span,
            },
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                span,
            } => {
                let saved = self.env.clone();
                let init = init.map(|i| match i {
                    ForInit::Let { name, ty, init } => {
                        let init = self.expr(init, Some(&ty));
                        self.env.insert(name.clone(), ty.clone());
                        ForInit::Let {
                            name,
                            ty: self.ty(&ty),
                            init,
                        }
                    }
                    ForInit::Assign { lhs, rhs } => {
                        let expected = self.approx(&lhs);
                        ForInit::Assign {
                            lhs: self.expr(lhs, None),
                            rhs: self.expr(rhs, expected.as_ref()),
                        }
                    }
                    ForInit::Call(e) => ForInit::Call(self.expr(e, None)),
                });
                let invariants = invariants.into_iter().map(|e| self.expr(e, None)).collect();
                let decreases = decreases.map(|d| d.into_map(|e| self.expr(e, None)));
                let cond = cond.map(|c| self.expr(c, None));
                let step = step.map(|s| match s {
                    ForStep::Assign { lhs, rhs } => {
                        let expected = self.approx(&lhs);
                        ForStep::Assign {
                            lhs: self.expr(lhs, None),
                            rhs: self.expr(rhs, expected.as_ref()),
                        }
                    }
                    ForStep::Call(e) => ForStep::Call(self.expr(e, None)),
                });
                let body = self.block(body);
                self.env = saved;
                Stmt::For {
                    invariants,
                    decreases,
                    init,
                    cond,
                    step,
                    body,
                    span,
                }
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                span,
            } => Stmt::Switch {
                expr: self.expr(expr, None),
                cases: cases
                    .into_iter()
                    .map(|c| Case {
                        value: c.value,
                        stmts: self.stmts(c.stmts),
                        span: c.span,
                    })
                    .collect(),
                default: default.map(|stmts| self.stmts(stmts)),
                span,
            },
            Stmt::Return { value, span, tail } => {
                let ret = self.ret.clone();
                Stmt::Return {
                    value: value.map(|e| self.expr(e, Some(&ret))),
                    span,
                    tail,
                }
            }
            Stmt::Defer { body, span } => Stmt::Defer {
                body: self.block(body),
                span,
            },
            Stmt::Unsafe { body, span } => Stmt::Unsafe {
                body: self.block(body),
                span,
            },
            Stmt::Block(b) => Stmt::Block(self.block(b)),
            Stmt::Expr { expr, span } => Stmt::Expr {
                expr: self.expr(expr, None),
                span,
            },
            Stmt::Discard { expr, span } => Stmt::Discard {
                expr: self.expr(expr, None),
                span,
            },
            Stmt::Break { .. } | Stmt::Continue { .. } => stmt,
        }
    }

    fn boxed(&mut self, expr: Expr, expected: Option<&TypeExpr>) -> Box<Expr> {
        Box::new(self.expr(expr, expected))
    }

    /// Rewrite `expr`, whose context expects a value of type `expected`
    /// (unmangled) when known.
    fn expr(&mut self, expr: Expr, expected: Option<&TypeExpr>) -> Expr {
        match expr {
            Expr::StructLit { name, fields, span } => self.struct_lit(name, fields, span, expected),
            Expr::Cast { ty, expr: e, span } => Expr::Cast {
                ty: self.ty(&ty),
                expr: self.boxed(*e, None),
                span,
            },
            Expr::SizeOf { ty, span } => Expr::SizeOf {
                ty: self.ty(&ty),
                span,
            },
            Expr::None { ty, span } => Expr::None {
                ty: self.ty(&ty),
                span,
            },
            Expr::Null { ty, span } => Expr::Null {
                ty: self.ty(&ty),
                span,
            },
            Expr::Call { callee, args, span } => {
                if let Expr::Ident { name, span: at } = callee.as_ref()
                    && let Some((enum_name, idx)) = self.generic_variant(name)
                {
                    return self.generic_ctor(&enum_name, idx, at.clone(), args, span, expected);
                }
                // A struct literal (or a generic enum's variant) passed to a
                // fn takes the parameter's type; a method's receiver is
                // the first parameter.
                let params: Vec<TypeExpr> = match callee.as_ref() {
                    Expr::Ident { name, .. } => self
                        .fns
                        .get(name)
                        .filter(|f| f.generics.is_empty())
                        .map(|f| f.params.iter().map(|p| p.ty.clone()).collect())
                        .unwrap_or_default(),
                    Expr::Field { base, field, .. } => self
                        .approx(base)
                        .and_then(|recv| struct_name_of(&recv))
                        .and_then(|t| self.fns.get(&format!("{}_{}", t, field)))
                        .filter(|f| f.generics.is_empty())
                        .map(|f| f.params.iter().skip(1).map(|p| p.ty.clone()).collect())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                Expr::Call {
                    callee: self.boxed(*callee, None),
                    args: args
                        .into_iter()
                        .enumerate()
                        .map(|(i, a)| self.expr(a, params.get(i)))
                        .collect(),
                    span,
                }
            }
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op,
                lhs: self.boxed(*lhs, None),
                rhs: self.boxed(*rhs, None),
                span,
            },
            Expr::Unary { op, operand, span } => Expr::Unary {
                op,
                operand: self.boxed(*operand, None),
                span,
            },
            Expr::Paren { inner, span } => Expr::Paren {
                inner: self.boxed(*inner, expected),
                span,
            },
            Expr::Field { base, field, span } => Expr::Field {
                base: self.boxed(*base, None),
                field,
                span,
            },
            Expr::Addr { operand, span } => Expr::Addr {
                operand: self.boxed(*operand, None),
                span,
            },
            Expr::AddrM { operand, span } => Expr::AddrM {
                operand: self.boxed(*operand, None),
                span,
            },
            Expr::Deref { operand, span } => Expr::Deref {
                operand: self.boxed(*operand, None),
                span,
            },
            Expr::At { base, index, span } => Expr::At {
                base: self.boxed(*base, None),
                index: self.boxed(*index, None),
                span,
            },
            Expr::Some { value, span } => {
                let inner = match expected {
                    Some(TypeExpr::Opt(t)) => Some((**t).clone()),
                    _ => None,
                };
                Expr::Some {
                    value: self.boxed(*value, inner.as_ref()),
                    span,
                }
            }
            Expr::Ok { value, span } => {
                let inner = match expected {
                    Some(TypeExpr::Res(t, _)) => Some((**t).clone()),
                    _ => None,
                };
                Expr::Ok {
                    value: self.boxed(*value, inner.as_ref()),
                    span,
                }
            }
            Expr::Err { value, span } => {
                let inner = match expected {
                    Some(TypeExpr::Res(_, e)) => Some((**e).clone()),
                    _ => None,
                };
                Expr::Err {
                    value: self.boxed(*value, inner.as_ref()),
                    span,
                }
            }
            Expr::Is { tag, value, span } => Expr::Is {
                tag,
                value: self.boxed(*value, None),
                span,
            },
            Expr::IsVariant {
                value,
                variant,
                span,
            } => {
                let ty = self.approx(&value).unwrap_or(TypeExpr::Void);
                let variant = self.variant_at(&variant, &ty, &span);
                Expr::IsVariant {
                    value: self.boxed(*value, None),
                    variant,
                    span,
                }
            }
            Expr::Ident { name, span } if self.generic_variant(&name).is_some() => {
                self.generic_unit(name, span, expected)
            }
            Expr::ArrayLit { elems, count, span } => {
                let elem = match expected {
                    Some(TypeExpr::Arr(t, _)) => Some((**t).clone()),
                    _ => None,
                };
                Expr::ArrayLit {
                    elems: elems
                        .into_iter()
                        .map(|e| self.expr(e, elem.as_ref()))
                        .collect(),
                    count,
                    span,
                }
            }
            Expr::FloatFn { op, value, span } => Expr::FloatFn {
                op,
                value: self.boxed(*value, None),
                span,
            },
            Expr::UnwrapOr {
                value,
                default,
                span,
            } => {
                // The default has the payload's type.
                let payload = match self.approx(&value) {
                    Some(TypeExpr::Opt(t)) | Some(TypeExpr::Res(t, _)) => Some(*t),
                    _ => expected.cloned(),
                };
                Expr::UnwrapOr {
                    value: self.boxed(*value, None),
                    default: self.boxed(*default, payload.as_ref()),
                    span,
                }
            }
            // Everything else (sub-slices, integer builtins, quantifiers):
            // its operands, with no type expected.
            other => other.map_children(|c| self.expr(c.clone(), None)),
        }
    }

    /// A contract clause: variants named in it (`is(result, Opt2_Some2)`)
    /// are rewritten like in a body.
    fn contract(&mut self, e: Expr) -> Expr {
        self.expr(e, None)
    }

    /// The generic enum (canonical name) and index of the variant `name`
    /// names, unless `name` is a local.
    fn generic_variant(&self, name: &str) -> Option<(String, usize)> {
        if self.env.contains_key(name) {
            return None;
        }
        crate::typecheck::find_variant(self.generics.enums, name)
            .map(|(e, idx, _)| (e.to_string(), idx))
    }

    /// The generic enum instantiation `ty` names (through a reference),
    /// as `(enum, mangled instantiation)`; registers the instantiation.
    fn instance_of(&mut self, ty: &TypeExpr) -> Option<(String, String)> {
        let ty = crate::untrusted::erase(ty);
        let inner = match &ty {
            TypeExpr::Ref(t) | TypeExpr::Mref(t) => t.as_ref(),
            t => t,
        };
        let TypeExpr::NamedGeneric(n, args) = inner else {
            return None;
        };
        let decl = self.generics.enums.get(n)?;
        if decl.generics.len() != args.len() {
            return None;
        }
        match self.ty(inner) {
            TypeExpr::Named(m) => Some((n.clone(), m)),
            _ => None,
        }
    }

    /// The variant `name` (in a pattern or `is`) of a value of type
    /// `ty`: for a variant of a generic enum, the variant of the
    /// instantiation `ty` names (`Opt2_Some2` -> `Opt2_i32_Some2`).
    fn variant_at(&mut self, name: &str, ty: &TypeExpr, span: &crate::ast::Span) -> String {
        let Some((enum_name, idx, _)) = crate::typecheck::find_variant(self.generics.enums, name)
            .map(|(e, i, v)| (e.to_string(), i, v.clone()))
        else {
            return name.to_string();
        };
        let variant = self.generics.enums[&enum_name].variants[idx].name.clone();
        match self.instance_of(ty) {
            Some((e, mangled)) if e == enum_name => format!("{}_{}", mangled, variant),
            _ => {
                self.cannot_tell(&enum_name, span);
                name.to_string()
            }
        }
    }

    /// Report a generic enum value whose instantiation the pass can't
    /// tell (the type checker accepted it, so this is a limit of the
    /// pass's own inference, not an error in the program's types).
    fn cannot_tell(&mut self, enum_name: &str, span: &crate::ast::Span) {
        let short = enum_name.rsplit("::").next().unwrap_or(enum_name);
        let params = self.generics.enums[enum_name].generics.len();
        self.errors.push(CompileError::type_error_with_hint(
            format!("can't tell which `{short}[...]` this is"),
            span.clone(),
            self.source,
            format!(
                "give the value a declared type first: `let v: {short}[{}] = ...;`, then use `v`",
                vec!["..."; params].join(", ")
            ),
        ));
    }

    /// `E_V(args)` for variant `idx` of the generic enum `enum_name`: the
    /// constructor of the instantiation the context expects, else the one
    /// the arguments' types fix (as the type checker inferred it).
    fn generic_ctor(
        &mut self,
        enum_name: &str,
        idx: usize,
        callee_span: crate::ast::Span,
        args: Vec<Expr>,
        span: crate::ast::Span,
        expected: Option<&TypeExpr>,
    ) -> Expr {
        let decl = &self.generics.enums[enum_name];
        let variant = decl.variants[idx].clone();
        let params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
        let fields = variant.fields.clone().unwrap_or_default();
        // An `untrusted(Maybe[u8])` parameter expects a `Maybe[u8]`.
        let expected = expected.map(crate::untrusted::erase);
        let type_args: Option<Vec<TypeExpr>> = match expected.as_ref() {
            Some(TypeExpr::NamedGeneric(n, a)) if n == enum_name && a.len() == params.len() => {
                Some(a.clone())
            }
            _ => {
                let mut subst: HashMap<String, TypeExpr> = HashMap::new();
                for (arg, formal) in args.iter().zip(&fields) {
                    if let Some(t) = self.approx(arg) {
                        unify_generic(formal, &t, &params, &mut subst);
                    }
                }
                params.iter().map(|p| subst.get(p).cloned()).collect()
            }
        };
        let unknown = |t: &TypeExpr| match t {
            TypeExpr::Void => true,
            TypeExpr::Named(n) => params.contains(n),
            _ => false,
        };
        let type_args = type_args.filter(|a| !a.iter().any(|t| holds_by_value(t, &unknown)));
        let Some(type_args) = type_args else {
            self.cannot_tell(enum_name, &span);
            let args = args.into_iter().map(|a| self.expr(a, None)).collect();
            return Expr::Call {
                callee: Box::new(Expr::Ident {
                    name: format!("{}_{}", enum_name, variant.name),
                    span: callee_span,
                }),
                args,
                span,
            };
        };
        let subst = build_subst(&self.generics.enums[enum_name].generics, &type_args);
        let payload: Vec<TypeExpr> = fields.iter().map(|t| substitute(t, &subst)).collect();
        let args = args
            .into_iter()
            .enumerate()
            .map(|(i, a)| self.expr(a, payload.get(i)))
            .collect();
        let mangled = match self.ty(&TypeExpr::NamedGeneric(enum_name.to_string(), type_args)) {
            TypeExpr::Named(m) => m,
            other => other.to_string(),
        };
        Expr::Call {
            callee: Box::new(Expr::Ident {
                name: format!("{}_{}", mangled, variant.name),
                span: callee_span,
            }),
            args,
            span,
        }
    }

    /// A unit variant `E_W` of a generic enum: the one of the
    /// instantiation the context expects (the type checker required one).
    fn generic_unit(
        &mut self,
        name: String,
        span: crate::ast::Span,
        expected: Option<&TypeExpr>,
    ) -> Expr {
        let Some((enum_name, idx)) = self.generic_variant(&name) else {
            return Expr::Ident { name, span };
        };
        let variant = self.generics.enums[&enum_name].variants[idx].name.clone();
        match expected.and_then(|t| self.instance_of(t)) {
            Some((e, mangled)) if e == enum_name => Expr::Ident {
                name: format!("{}_{}", mangled, variant),
                span,
            },
            _ => {
                self.cannot_tell(&enum_name, &span);
                Expr::Ident { name, span }
            }
        }
    }

    /// A struct literal. A generic struct's type arguments come from the
    /// expected type when the context fixes one (the typechecker made the
    /// literal's type equal to it), else from the field values' types;
    /// the literal is renamed to the mangled instantiation.
    fn struct_lit(
        &mut self,
        name: String,
        fields: Vec<FieldInit>,
        span: crate::ast::Span,
        expected: Option<&TypeExpr>,
    ) -> Expr {
        let Some(decl) = self.generics.structs.get(&name) else {
            // A plain struct: its fields' declared types are expected.
            let decl_fields = self
                .structs
                .get(&name)
                .map(|d| d.fields.clone())
                .unwrap_or_default();
            let fields = fields
                .into_iter()
                .map(|f| {
                    let ty = decl_fields
                        .iter()
                        .find(|d| d.name == f.name)
                        .map(|d| d.ty.clone());
                    FieldInit {
                        name: f.name,
                        value: self.expr(f.value, ty.as_ref()),
                        span: f.span,
                    }
                })
                .collect();
            return Expr::StructLit { name, fields, span };
        };
        let type_params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
        let type_args: Vec<TypeExpr> = match expected {
            Some(TypeExpr::NamedGeneric(n, args))
                if *n == name && args.len() == type_params.len() =>
            {
                args.clone()
            }
            _ => {
                let mut subst: HashMap<String, TypeExpr> = HashMap::new();
                for fld in &fields {
                    if let Some(decl_field) = decl.fields.iter().find(|d| d.name == fld.name) {
                        let arg_ty = self.approx(&fld.value).unwrap_or(TypeExpr::Void);
                        unify_generic(&decl_field.ty, &arg_ty, &type_params, &mut subst);
                    }
                }
                type_params
                    .iter()
                    .map(|p| {
                        subst
                            .get(p)
                            .cloned()
                            .unwrap_or_else(|| TypeExpr::Named(p.clone()))
                    })
                    .collect()
            }
        };
        let subst = build_subst(&decl.generics, &type_args);
        // A field of a type the arguments leave unknown has no C type.
        let unknown = |t: &TypeExpr| match t {
            TypeExpr::Void => true,
            TypeExpr::Named(n) => type_params.contains(n),
            _ => false,
        };
        let decl_fields: Vec<(String, TypeExpr)> = decl
            .fields
            .iter()
            .map(|f| (f.name.clone(), substitute(&f.ty, &subst)))
            .collect();
        if let Some((field, _)) = decl_fields
            .iter()
            .find(|(_, t)| holds_by_value(t, &unknown))
        {
            self.errors.push(CompileError::type_error_with_hint(
                format!(
                    "cannot infer the type arguments of `{name}` for this literal \
                     (the type of field `{field}` is unknown)"
                ),
                span.clone(),
                self.source,
                format!("give the literal a type from its context, e.g. `let v: {name}[...] = {name} {{ ... }};`"),
            ));
        }
        let fields = fields
            .into_iter()
            .map(|f| {
                let ty = decl_fields
                    .iter()
                    .find(|(n, _)| *n == f.name)
                    .map(|(_, t)| t.clone());
                FieldInit {
                    name: f.name,
                    value: self.expr(f.value, ty.as_ref()),
                    span: f.span,
                }
            })
            .collect();
        // Registered like any reference to the instance (arguments mangled).
        let mangled = match self.ty(&TypeExpr::NamedGeneric(name.clone(), type_args)) {
            TypeExpr::Named(m) => m,
            _ => mangled_name(&name, &[]),
        };
        Expr::StructLit {
            name: mangled,
            fields,
            span,
        }
    }
}

/// Whether a value of type `ty` stores a `bad` type by value (not
/// behind a pointer), so C needs that type's size.
fn holds_by_value(ty: &TypeExpr, bad: &impl Fn(&TypeExpr) -> bool) -> bool {
    if bad(ty) {
        return true;
    }
    match ty {
        TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => holds_by_value(t, bad),
        TypeExpr::Res(a, b) => holds_by_value(a, bad) || holds_by_value(b, bad),
        _ => false,
    }
}

/// Pick a generic-fn candidate by bare name. With a single candidate
/// (the common case) returns it directly. With multiple, walks them
/// and picks the one whose parameter shapes unify cleanly against
/// the actual call arguments — proper overload resolution by
/// parameter shape. Lets `vec::len[T]` and `hashmap::len[K, V]`
/// coexist under the same bare name because the receiver type
/// disambiguates at every call site.
fn pick_first_candidate(generic_fns: &HashMap<String, Vec<FnDecl>>, name: &str) -> Option<FnDecl> {
    generic_fns.get(name).and_then(|v| v.first().cloned())
}

/// Smart picker: choose the candidate whose declared parameter types
/// unify cleanly with the actual argument shapes. Falls back to the
/// first candidate when nothing unifies cleanly — that lets a buggy
/// call still surface a useful downstream type error instead of
/// silently picking nothing.
fn pick_candidate_for_call(
    generic_fns: &HashMap<String, Vec<FnDecl>>,
    name: &str,
    args: &[Expr],
    subst: &HashMap<String, TypeExpr>,
    env: &HashMap<String, TypeExpr>,
    structs: &HashMap<String, StructDecl>,
    fns: &HashMap<String, FnDecl>,
) -> Option<FnDecl> {
    let candidates = generic_fns.get(name)?;
    if candidates.len() == 1 {
        return Some(candidates[0].clone());
    }
    // Multi-candidate overload resolution. A candidate is "clean"
    // when it has matching arity AND `unify_generic` resolves every
    // declared type parameter via the actual argument types.
    for c in candidates {
        if c.params.len() != args.len() {
            continue;
        }
        let type_params: Vec<String> = c.generics.iter().map(|p| p.name.clone()).collect();
        let mut inferred: HashMap<String, TypeExpr> = HashMap::new();
        for (arg, param) in args.iter().zip(c.params.iter()) {
            let arg_ty = approx_expr_type(arg, subst, env, structs, fns);
            unify_generic(&param.ty, &arg_ty, &type_params, &mut inferred);
        }
        if type_params.iter().all(|p| inferred.contains_key(p)) {
            return Some(c.clone());
        }
    }
    candidates.first().cloned()
}

/// Walking context for monomorphization.
struct MonoCtx<'a> {
    /// All generic-fn declarations in the program, keyed by bare name.
    /// Multiple entries per name when several mods define a generic
    /// with the same identifier (e.g. `vec::concat[T]` and a future
    /// `mod foo` declaring its own `concat[U, V]`). At a call site,
    /// `pick_generic_candidate` walks the candidates and selects the
    /// one whose parameter shapes unify cleanly with the actual args.
    generic_fns: HashMap<String, Vec<FnDecl>>,
    /// All generic struct declarations, keyed by name.
    generic_structs: HashMap<String, StructDecl>,
    /// Every struct declaration (generic + non-generic), keyed by name.
    /// Used by `approx_expr_type`'s Field handler to look up the type of
    /// a struct field — required when a generic call site's argument is
    /// `addr(struct.field)` and we need to recover the field type to
    /// drive type-argument inference.
    all_structs: HashMap<String, StructDecl>,
    /// Every fn declaration (including non-generic), keyed by bare name.
    /// Used by `approx_expr_type`'s Ident handler to recover the
    /// `fn(P) -> R` type when an identifier passed to a higher-order
    /// generic call is a free function (e.g. `vec::map(addr(v), double)`).
    all_fns: HashMap<String, FnDecl>,
    /// The type of every `const`, keyed like `all_fns`. Seeds each
    /// function's local type environment, so a constant passed to a
    /// generic (`vec::new(K)`) fixes `T` to its type rather than to a
    /// type named after the constant.
    consts: HashMap<String, TypeExpr>,
    /// Symbol table used to identify generic call sites by name lookup.
    /// Currently unused — callee resolution looks up `generic_fns`
    /// directly so mod-internal calls work, but kept for future passes
    /// that need scope-aware resolution (e.g. capability checks).
    #[allow(dead_code)]
    symbols: &'a SymbolTable,
    /// Source text — passed to error constructors so spans render properly.
    source: &'a str,
    /// `(type_name → set of traits implemented)`. Built by walking
    /// `Item::Impl` entries that name a trait. Used to verify bound
    /// satisfaction when specializing generic instantiations.
    trait_impls: HashMap<String, HashSet<String>>,
    /// Known fn instantiations keyed by mangled name. The value records the
    /// original (fn_name, type_args) tuple so pass 2 can specialize the body.
    /// Mangled-name keying side-steps `Vec<TypeExpr>: !Hash`.
    instantiations: HashMap<String, (String, Vec<TypeExpr>)>,
    /// Worklist for transitive fn instantiation discovery.
    worklist: Vec<(String, Vec<TypeExpr>)>,
    /// Bound-satisfaction errors accumulated during the collect pass.
    errors: Vec<CompileError>,
    /// Errors found while rewriting call sites (pass 2), which only
    /// has shared access to the context.
    rewrite_errors: std::cell::RefCell<Vec<CompileError>>,
    /// The instantiations the body being walked asks for, in order and
    /// without repeats, when they are noted for its record (RFC 0015
    /// phase 2).
    requests: Option<Vec<(String, Vec<TypeExpr>)>>,
}

/// The program's generic structs and enums, by canonical name: the types
/// the type pass specializes per instantiation.
pub(crate) struct GenericTypes<'a> {
    pub(crate) structs: &'a HashMap<String, StructDecl>,
    pub(crate) enums: &'a HashMap<String, EnumDecl>,
    /// Two different instantiations that mangle to one C name
    /// (`A[B_c]` and `A_B[c]` are both `A_B_c`), as `(name, first, second)`.
    pub(crate) collisions: std::cell::RefCell<Vec<(String, String, String)>>,
}

impl GenericTypes<'_> {
    fn contains(&self, name: &str) -> bool {
        self.structs.contains_key(name) || self.enums.contains_key(name)
    }
}

/// Rewrite a `TypeExpr` so every `NamedGeneric(name, args)` referring to a
/// generic struct or enum becomes `Named(mangled)`. Also registers each
/// instantiation in `struct_insts` (structs and enums alike, keyed by
/// mangled name) so pass 2 can emit a specialized definition.
fn mangle_type_refs(
    ty: &TypeExpr,
    generics: &GenericTypes<'_>,
    struct_insts: &mut HashMap<String, (String, Vec<TypeExpr>)>,
) -> TypeExpr {
    match ty {
        TypeExpr::NamedGeneric(name, args) => {
            // First, recurse into args so nested generics are mangled too.
            let new_args: Vec<TypeExpr> = args
                .iter()
                .map(|a| mangle_type_refs(a, generics, struct_insts))
                .collect();
            if generics.contains(name) {
                let mangled = mangled_name(name, &new_args);
                TYPE_USES.with(|u| {
                    if let Some(uses) = u.borrow_mut().as_mut() {
                        uses.insert(mangled.clone());
                    }
                });
                match struct_insts.get(&mangled) {
                    Some(first) if *first != (name.clone(), new_args.clone()) => {
                        let shown = |n: &str, a: &[TypeExpr]| {
                            TypeExpr::NamedGeneric(n.to_string(), a.to_vec()).to_string()
                        };
                        generics.collisions.borrow_mut().push((
                            mangled.clone(),
                            shown(&first.0, &first.1),
                            shown(name, &new_args),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        struct_insts.insert(mangled.clone(), (name.clone(), new_args));
                    }
                }
                TypeExpr::Named(mangled)
            } else {
                TypeExpr::NamedGeneric(name.clone(), new_args)
            }
        }
        TypeExpr::Ref(inner) => {
            TypeExpr::Ref(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Mref(inner) => {
            TypeExpr::Mref(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Raw(inner) => {
            TypeExpr::Raw(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Rawm(inner) => {
            TypeExpr::Rawm(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Own(inner) => {
            TypeExpr::Own(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Slice(inner) => {
            TypeExpr::Slice(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Arr(inner, n) => TypeExpr::Arr(
            Box::new(mangle_type_refs(inner, generics, struct_insts)),
            n.clone(),
        ),
        TypeExpr::Opt(inner) => {
            TypeExpr::Opt(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Untrusted(inner) => {
            TypeExpr::Untrusted(Box::new(mangle_type_refs(inner, generics, struct_insts)))
        }
        TypeExpr::Res(a, b) => TypeExpr::Res(
            Box::new(mangle_type_refs(a, generics, struct_insts)),
            Box::new(mangle_type_refs(b, generics, struct_insts)),
        ),
        TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => TypeExpr::Fn {
            is_unsafe: *is_unsafe,
            params: params
                .iter()
                .map(|p| mangle_type_refs(p, generics, struct_insts))
                .collect(),
            ret: Box::new(mangle_type_refs(ret, generics, struct_insts)),
        },
        TypeExpr::Named(_) | TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => {
            ty.clone()
        }
    }
}

/// Filter generic functions out of a module's body. Specialized
/// instantiations are appended at the top level by mono's pass 2;
/// leaving the generic declarations inside the module would cause lower
/// to emit them with literal `T` types, breaking the C output.
///
/// Non-generic items inside the mod are preserved, but their bodies are
/// rewritten so any calls to generic helpers point at the specialized
/// mangled name (e.g. `vec::push` -> `push_u8`). Nested mods recurse.
fn strip_generic_fns_from_mod(m: &crate::ast::ModDecl, ctx: &MonoCtx) -> crate::ast::ModDecl {
    let new_body = m.body.as_ref().map(|items| {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Fn(f) if !f.generics.is_empty() => None,
                Item::Fn(f) => Some(Item::Fn(rewrite_fn(f, &HashMap::new(), ctx))),
                Item::Mod(inner) => Some(Item::Mod(strip_generic_fns_from_mod(inner, ctx))),
                _ => Some(item.clone()),
            })
            .collect()
    });
    crate::ast::ModDecl {
        is_pub: m.is_pub,
        name: m.name.clone(),
        body: new_body,
        span: m.span.clone(),
        header: m.header.clone(),
        inline: m.inline,
    }
}

/// Walk `items`, plus the bodies of any inline `Item::Mod`, gathering
/// generic function declarations, generic struct declarations, and
/// trait-impl mappings into the caller's hashmaps. Recursive so generics
/// declared inside a stdlib module (the prelude's `mod math` is the
/// canonical case) are visible to mono.
fn collect_items_recursive(
    items: &[Item],
    module_path: &[String],
    generic_fns: &mut HashMap<String, Vec<FnDecl>>,
    generic_structs: &mut HashMap<String, StructDecl>,
    all_structs: &mut HashMap<String, StructDecl>,
    all_fns: &mut HashMap<String, FnDecl>,
    trait_impls: &mut HashMap<String, HashSet<String>>,
) {
    for item in items {
        match item {
            Item::Fn(f) => {
                // Keyed by the name call sites use after the resolver's
                // qualification pass: the bare name for a root fn, the
                // `::` path for a fn in a module. A module fn is never
                // registered under its bare name, so a user's root
                // `len` can't be matched to `vec::len` (issue #118).
                let key = if module_path.is_empty() {
                    f.name.clone()
                } else {
                    format!("{}::{}", module_path.join("::"), f.name)
                };
                if !f.generics.is_empty() {
                    generic_fns.entry(key.clone()).or_default().push(f.clone());
                }
                // Only signatures are read from `all_fns`: copying every
                // body was a sixth of `fastc check` at 100K lines (#231).
                all_fns.insert(key, signature_of(f));
            }
            Item::Enum(e) => {
                for (key, ctor) in variant_ctors(e, module_path) {
                    all_fns.insert(key, ctor);
                }
            }
            Item::Struct(s) => {
                // References to a module's struct, generic or not, are
                // qualified by the resolver (#124, #132).
                let key = if module_path.is_empty() {
                    s.name.clone()
                } else {
                    format!("{}::{}", module_path.join("::"), s.name)
                };
                if !s.generics.is_empty() {
                    generic_structs.insert(key.clone(), s.clone());
                }
                all_structs.insert(key, s.clone());
            }
            Item::Impl(block) => {
                if let Some(trait_name) = &block.trait_name {
                    trait_impls
                        .entry(block.target.clone())
                        .or_default()
                        .insert(trait_name.clone());
                    if !module_path.is_empty() {
                        // A module's own types are referenced qualified.
                        let qualified = format!("{}::{}", module_path.join("::"), block.target);
                        trait_impls
                            .entry(qualified)
                            .or_default()
                            .insert(trait_name.clone());
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let mut new_path = module_path.to_vec();
                    new_path.push(m.name.clone());
                    collect_items_recursive(
                        body,
                        &new_path,
                        generic_fns,
                        generic_structs,
                        all_structs,
                        all_fns,
                        trait_impls,
                    );
                }
            }
            _ => {}
        }
    }
}

/// The declaration (with its body) of the function at `path`, such as
/// `hashmap::hm_str_hash`, looking through `mod` bodies.
fn find_fn<'a>(items: &'a [Item], path: &str) -> Option<&'a FnDecl> {
    match path.split_once("::") {
        Some((module, rest)) => items.iter().find_map(|item| match item {
            Item::Mod(m) if m.name == module => find_fn(m.body.as_deref()?, rest),
            _ => None,
        }),
        None => items.iter().find_map(|item| match item {
            Item::Fn(f) if f.name == path => Some(f),
            _ => None,
        }),
    }
}

/// `f` without its body, contracts and examples: what [`MonoCtx::all_fns`]
/// needs of a function.
fn signature_of(f: &FnDecl) -> FnDecl {
    FnDecl {
        is_pub: f.is_pub,
        is_unsafe: f.is_unsafe,
        name: f.name.clone(),
        generics: f.generics.clone(),
        params: f.params.clone(),
        return_type: f.return_type.clone(),
        body: crate::ast::Block {
            stmts: Vec::new(),
            span: f.body.span.clone(),
        },
        span: f.span.clone(),
        doc_comments: Vec::new(),
        annotations: f.annotations.clone(),
        requires: Vec::new(),
        ensures: Vec::new(),
        mem: None,
        panics: None,
        purity: None,
        complexity: None,
        is_test: f.is_test,
        test_name: None,
        test_domains: Vec::new(),
        verify: f.verify,
        implements: None,
        examples: Vec::new(),
        decreases: None,
    }
}

/// The declared type of every `const` in `items`, by the name a use of
/// it has after qualification (`K`, `m::K`).
fn collect_const_types(
    items: &[Item],
    module_path: &[String],
    out: &mut HashMap<String, TypeExpr>,
) {
    for item in items {
        match item {
            Item::Const(c) => {
                let key = if module_path.is_empty() {
                    c.name.clone()
                } else {
                    format!("{}::{}", module_path.join("::"), c.name)
                };
                out.insert(key, c.ty.clone());
            }
            // A unit variant is a value of its enum (of a generic enum, its
            // type comes from the context).
            Item::Enum(e) if e.generics.is_empty() => {
                let q = |n: &str| {
                    if module_path.is_empty() {
                        n.to_string()
                    } else {
                        format!("{}::{}", module_path.join("::"), n)
                    }
                };
                for v in e.variants.iter().filter(|v| v.fields.is_none()) {
                    out.insert(
                        q(&format!("{}_{}", e.name, v.name)),
                        TypeExpr::Named(q(&e.name)),
                    );
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let mut path = module_path.to_vec();
                    path.push(m.name.clone());
                    collect_const_types(body, &path, out);
                }
            }
            _ => {}
        }
    }
}

impl<'a> MonoCtx<'a> {
    fn new(file: &'a File, symbols: &'a SymbolTable, source: &'a str) -> Self {
        let mut generic_fns: HashMap<String, Vec<FnDecl>> = HashMap::new();
        let mut generic_structs = HashMap::new();
        let mut all_structs = HashMap::new();
        let mut all_fns = HashMap::new();
        let mut trait_impls: HashMap<String, HashSet<String>> = HashMap::new();
        collect_items_recursive(
            &file.items,
            &[],
            &mut generic_fns,
            &mut generic_structs,
            &mut all_structs,
            &mut all_fns,
            &mut trait_impls,
        );
        let mut consts = HashMap::new();
        collect_const_types(&file.items, &[], &mut consts);
        Self {
            generic_fns,
            generic_structs,
            all_structs,
            all_fns,
            consts,
            symbols,
            source,
            trait_impls,
            instantiations: HashMap::new(),
            worklist: Vec::new(),
            errors: Vec::new(),
            rewrite_errors: Default::default(),
            requests: None,
        }
    }

    /// Instantiate `fn_name` at `type_args`, once.
    fn instantiate(&mut self, fn_name: &str, type_args: &[TypeExpr]) {
        if let Some(r) = &mut self.requests
            && !r.iter().any(|(n, a)| n == fn_name && a == type_args)
        {
            r.push((fn_name.to_string(), type_args.to_vec()));
        }
        let mangled = mangled_name(fn_name, type_args);
        if let std::collections::hash_map::Entry::Vacant(e) = self.instantiations.entry(mangled) {
            e.insert((fn_name.to_string(), type_args.to_vec()));
            self.worklist
                .push((fn_name.to_string(), type_args.to_vec()));
        }
    }

    /// The prelude's hm_hash dispatches here because Hash::hash predates
    /// keyed maps. Hash Str bytes directly (djb2 collisions survive final
    /// mixing) and preserve all integer bits even on 32-bit targets.
    /// Resolve the full path and check the declaration's origin so a user
    /// type named Str still goes through the generic Hash implementation.
    fn hashmap_hasher(&self, args: &[TypeExpr]) -> Option<&'static str> {
        let name = match args {
            [TypeExpr::Named(path)] => {
                let decl = self.all_structs.get(path)?;
                if decl.name != "Str" || decl.span.start < crate::diag::files::PRELUDE_BASE {
                    return None;
                }
                "hashmap::hm_str_hash"
            }
            [TypeExpr::Primitive(PrimitiveType::U64)] => "hashmap::hm_u64_hash",
            [TypeExpr::Primitive(PrimitiveType::I64)] => "hashmap::hm_i64_hash",
            _ => return None,
        };
        Some(name)
    }

    /// For each declared type parameter, verify that the corresponding
    /// concrete type argument satisfies every bound. Pushes a structured
    /// `CompileError` per unsatisfied bound; does not short-circuit.
    fn check_bounds(&mut self, generic_fn: &FnDecl, type_args: &[TypeExpr]) {
        for (tp, arg) in generic_fn.generics.iter().zip(type_args.iter()) {
            if tp.bounds.is_empty() {
                continue;
            }
            let arg_name = match arg {
                TypeExpr::Named(n) => n.clone(),
                TypeExpr::Primitive(p) => format!("{:?}", p).to_lowercase(),
                _ => format!("{:?}", arg),
            };
            let impls_for_arg = self.trait_impls.get(&arg_name).cloned().unwrap_or_default();
            for bound in &tp.bounds {
                if !impls_for_arg.contains(bound) {
                    self.errors.push(CompileError::resolve(
                        format!(
                            "type '{}' does not implement trait '{}' (required by type parameter '{}' on '{}')",
                            arg_name, bound, tp.name, generic_fn.name
                        ),
                        generic_fn.span.clone(),
                        self.source,
                    ));
                }
            }
        }
    }

    /// Walk a block, recording every reachable generic call site.
    fn collect_in_block(
        &mut self,
        block: &Block,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        let saved = env.clone();
        self.collect_body(block, subst, env);
        // Restore lexical scope — any `let`s declared inside the block leave
        // when the block ends. Cheap snapshot/restore beats threading a
        // separate scope stack.
        *env = saved;
    }

    // The top-level function environment is discarded after collection.
    // Only nested blocks need collect_in_block's scope restoration.
    fn collect_body(
        &mut self,
        block: &Block,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        for s in &block.stmts {
            self.collect_in_stmt(s, subst, env);
        }
    }

    fn collect_in_stmt(
        &mut self,
        stmt: &Stmt,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        match stmt {
            Stmt::Let { name, ty, init, .. } => {
                self.collect_in_expr(init, subst, env);
                env.insert(name.clone(), substitute(ty, subst));
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.collect_in_expr(lhs, subst, env);
                self.collect_in_expr(rhs, subst, env);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.collect_in_expr(cond, subst, env);
                self.collect_in_block(then_block, subst, env);
                if let Some(e) = else_block {
                    self.collect_in_else(e, subst, env);
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.collect_in_expr(scrutinee, subst, env);
                let scr_ty =
                    approx_expr_type(scrutinee, subst, env, &self.all_structs, &self.all_fns);
                for arm in arms {
                    let binders: Vec<(String, TypeExpr)> =
                        arm_binders(&arm.pattern, &scr_ty, &self.all_fns)
                            .into_iter()
                            .map(|(n, t)| (n, substitute(&t, subst)))
                            .collect();
                    with_bindings(env, &binders, |env| {
                        self.collect_in_block(&arm.body, subst, env)
                    });
                }
            }
            Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                self.collect_in_expr(expr, subst, env);
                let (ty, else_ty) = if_let_binding_types(
                    *pattern,
                    expr,
                    subst,
                    env,
                    &self.all_structs,
                    &self.all_fns,
                );
                with_binding(env, name, ty, |env| {
                    self.collect_in_block(then_block, subst, env)
                });
                if let Some(b) = else_block {
                    match else_name {
                        Some(n) => with_binding(env, n, else_ty, |env| {
                            self.collect_in_block(b, subst, env)
                        }),
                        None => self.collect_in_block(b, subst, env),
                    }
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                ..
            } => {
                self.collect_in_expr(cond, subst, env);
                for e in invariants {
                    self.collect_in_expr(e, subst, env);
                }
                self.collect_in_block(body, subst, env);
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                ..
            } => {
                if let Some(i) = init {
                    self.collect_in_for_init(i, subst, env);
                }
                if let Some(c) = cond {
                    self.collect_in_expr(c, subst, env);
                }
                if let Some(s) = step {
                    self.collect_in_for_step(s, subst, env);
                }
                self.collect_in_block(body, subst, env);
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.collect_in_expr(expr, subst, env);
                for c in cases {
                    for s in &c.stmts {
                        self.collect_in_stmt(s, subst, env);
                    }
                }
                if let Some(stmts) = default {
                    for s in stmts {
                        self.collect_in_stmt(s, subst, env);
                    }
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    self.collect_in_expr(e, subst, env);
                }
            }
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => {
                self.collect_in_block(body, subst, env);
            }
            Stmt::Block(b) => self.collect_in_block(b, subst, env),
            Stmt::Expr { expr, .. }
            | Stmt::Discard { expr, .. }
            | Stmt::Assert { cond: expr, .. } => {
                self.collect_in_expr(expr, subst, env);
            }
            Stmt::GhostLet { name, ty, init, .. } => {
                self.collect_in_expr(init, subst, env);
                env.insert(name.clone(), substitute(ty, subst));
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn collect_in_else(
        &mut self,
        br: &ElseBranch,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        match br {
            ElseBranch::ElseIf(b) => self.collect_in_stmt(b, subst, env),
            ElseBranch::Else(b) => self.collect_in_block(b, subst, env),
        }
    }

    fn collect_in_for_init(
        &mut self,
        fi: &ForInit,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        match fi {
            ForInit::Let { name, ty, init } => {
                self.collect_in_expr(init, subst, env);
                env.insert(name.clone(), substitute(ty, subst));
            }
            ForInit::Assign { lhs, rhs } => {
                self.collect_in_expr(lhs, subst, env);
                self.collect_in_expr(rhs, subst, env);
            }
            ForInit::Call(e) => self.collect_in_expr(e, subst, env),
        }
    }

    fn collect_in_for_step(
        &mut self,
        fs: &ForStep,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        match fs {
            ForStep::Assign { lhs, rhs } => {
                self.collect_in_expr(lhs, subst, env);
                self.collect_in_expr(rhs, subst, env);
            }
            ForStep::Call(e) => self.collect_in_expr(e, subst, env),
        }
    }

    fn collect_in_expr(
        &mut self,
        expr: &Expr,
        subst: &HashMap<String, TypeExpr>,
        env: &mut HashMap<String, TypeExpr>,
    ) {
        match expr {
            Expr::Call { callee, args, .. } => {
                for a in args {
                    self.collect_in_expr(a, subst, env);
                }
                if let Expr::Ident { name, .. } = callee.as_ref() {
                    // Look up the callee directly in `generic_fns`, which
                    // was populated by walking every Item — including those
                    // inside `mod` bodies. The symbol-table-based check
                    // would miss calls *between* mod-internal generic fns
                    // (e.g. `vec::new` -> `vec::with_capacity`) because
                    // those symbols don't live in the root scope unless
                    // explicitly re-imported.
                    if let Some(generic_fn) = pick_candidate_for_call(
                        &self.generic_fns,
                        name,
                        args,
                        subst,
                        env,
                        &self.all_structs,
                        &self.all_fns,
                    ) {
                        let generic_params: Vec<String> =
                            generic_fn.generics.iter().map(|p| p.name.clone()).collect();
                        if !generic_params.is_empty() {
                            {
                                let type_args = infer_type_args(
                                    &generic_fn,
                                    args,
                                    &generic_params,
                                    subst,
                                    env,
                                    &self.all_structs,
                                    &self.all_fns,
                                );
                                // Bound check: verify each (type_param, type_arg)
                                // pair satisfies the declared trait bounds.
                                self.check_bounds(&generic_fn, &type_args);
                                self.instantiate(name, &type_args);
                            }
                        }
                    }
                }
                self.collect_in_expr(callee, subst, env);
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.collect_in_expr(lhs, subst, env);
                self.collect_in_expr(rhs, subst, env);
            }
            Expr::Unary { operand, .. } => self.collect_in_expr(operand, subst, env),
            Expr::Paren { inner, .. } => self.collect_in_expr(inner, subst, env),
            Expr::Field { base, .. } => self.collect_in_expr(base, subst, env),
            Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. } => {
                self.collect_in_expr(operand, subst, env);
            }
            Expr::At { base, index, .. } => {
                self.collect_in_expr(base, subst, env);
                self.collect_in_expr(index, subst, env);
            }
            Expr::Cast { expr: e, .. } => self.collect_in_expr(e, subst, env),
            Expr::SizeOf { .. } => {}
            Expr::Some { value, .. }
            | Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Is { value, .. }
            | Expr::IsVariant { value, .. }
            | Expr::FloatFn { value, .. } => {
                self.collect_in_expr(value, subst, env);
            }
            Expr::UnwrapOr { value, default, .. } => {
                self.collect_in_expr(value, subst, env);
                self.collect_in_expr(default, subst, env);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.collect_in_expr(a, subst, env);
                }
            }
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.collect_in_expr(&f.value, subst, env);
                }
            }
            // Pure leaves.
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::Ident { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. } => {}
            Expr::ArrayLit { elems, .. } => {
                for x in elems {
                    self.collect_in_expr(x, subst, env);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.collect_in_expr(base, subst, env);
                self.collect_in_expr(lo, subst, env);
                self.collect_in_expr(hi, subst, env);
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.collect_in_expr(lo, subst, env);
                self.collect_in_expr(hi, subst, env);
                self.collect_in_expr(body, subst, env);
            }
            // Lifted away by desugar before mono runs.
            Expr::Closure { .. } => {
                unreachable!("Closure should have been lifted by desugar")
            }
        }
    }
}

/// Infer the concrete type arguments for a generic call.
fn infer_type_args<E: TyEnv>(
    generic_fn: &FnDecl,
    args: &[Expr],
    type_params: &[String],
    subst: &HashMap<String, TypeExpr>,
    env: &E,
    structs: &HashMap<String, StructDecl>,
    fns: &HashMap<String, FnDecl>,
) -> Vec<TypeExpr> {
    let mut inferred: HashMap<String, TypeExpr> = HashMap::new();
    for (arg_expr, param) in args.iter().zip(generic_fn.params.iter()) {
        let arg_ty = approx_expr_type(arg_expr, subst, env, structs, fns);
        unify_generic(&param.ty, &arg_ty, type_params, &mut inferred);
    }
    type_params
        .iter()
        .map(|p| {
            inferred
                .get(p)
                .cloned()
                .unwrap_or_else(|| TypeExpr::Named(p.clone()))
        })
        .map(|ty| substitute(&ty, subst))
        .collect()
}

/// Approximate the type of an expression. Looks up local variables in the
/// per-function `env` populated by walking `let` statements; everything
/// else is determined structurally. Enough for v1 inference, which only
/// needs literal and variable types at call sites.
fn approx_expr_type<E: TyEnv>(
    expr: &Expr,
    subst: &HashMap<String, TypeExpr>,
    env: &E,
    structs: &HashMap<String, StructDecl>,
    fns: &HashMap<String, FnDecl>,
) -> TypeExpr {
    match expr {
        Expr::IntLit { .. } => TypeExpr::Primitive(PrimitiveType::I32),
        Expr::FloatLit { .. } => TypeExpr::Primitive(PrimitiveType::F64),
        Expr::BoolLit { .. } => TypeExpr::Primitive(PrimitiveType::Bool),
        Expr::Cast { ty, .. } => substitute(ty, subst),
        Expr::SizeOf { .. } => TypeExpr::Primitive(PrimitiveType::Usize),
        // `vec::from_slice(bytes("abc"))` binds `T` from the literal.
        Expr::Bytes { .. } => TypeExpr::Slice(Box::new(TypeExpr::Primitive(PrimitiveType::U8))),
        Expr::CStr { .. } => TypeExpr::Raw(Box::new(TypeExpr::Primitive(PrimitiveType::U8))),
        Expr::Paren { inner, .. } => approx_expr_type(inner, subst, env, structs, fns),
        Expr::Addr { operand, .. } => {
            // Mirror typecheck: addr(x) has type ref(typeof x). Without
            // this, `push(addr(v), x)` cannot bind T from the receiver and
            // mono leaves the call generic.
            TypeExpr::Ref(Box::new(approx_expr_type(
                operand, subst, env, structs, fns,
            )))
        }
        Expr::AddrM { operand, .. } => TypeExpr::Mref(Box::new(approx_expr_type(
            operand, subst, env, structs, fns,
        ))),
        Expr::Deref { operand, .. } => match approx_expr_type(operand, subst, env, structs, fns) {
            TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => *inner,
            TypeExpr::Raw(inner) | TypeExpr::Rawm(inner) => *inner,
            other => other,
        },
        Expr::Field { base, field, .. } => {
            // Struct field projection. Look up the field's declared type
            // in `structs` so calls like `push(addrm(s.data), x)` can
            // drive T-inference when `s.data` is a generic struct field.
            let base_ty = approx_expr_type(base, subst, env, structs, fns);
            let core = match &base_ty {
                TypeExpr::Ref(t) | TypeExpr::Mref(t) => (**t).clone(),
                other => other.clone(),
            };
            match core {
                TypeExpr::Named(struct_name) => structs
                    .get(&struct_name)
                    .and_then(|d| d.fields.iter().find(|f| f.name == *field))
                    .map(|f| substitute(&f.ty, subst))
                    .unwrap_or(TypeExpr::Void),
                TypeExpr::NamedGeneric(struct_name, type_args) => {
                    if let Some(decl) = structs.get(&struct_name)
                        && decl.generics.len() == type_args.len()
                    {
                        let local_subst: HashMap<String, TypeExpr> = decl
                            .generics
                            .iter()
                            .zip(type_args.iter())
                            .map(|(p, a)| (p.name.clone(), a.clone()))
                            .collect();
                        if let Some(f) = decl.fields.iter().find(|f| f.name == *field) {
                            let after_inner = substitute(&f.ty, &local_subst);
                            return substitute(&after_inner, subst);
                        }
                    }
                    TypeExpr::Void
                }
                _ => TypeExpr::Void,
            }
        }
        Expr::Ident { name, .. } => {
            // Substitution first — handles `T` inside a specialized body.
            let from_subst = substitute(&TypeExpr::Named(name.clone()), subst);
            if !matches!(&from_subst, TypeExpr::Named(n) if n == name) {
                return from_subst;
            }
            // Then the local env — variable `b` declared `: bool`.
            if let Some(local_ty) = env.ty(name) {
                return local_ty.clone();
            }
            // Finally fall back to a top-level fn: a bare identifier that
            // names a function has type `fn(P...) -> R`. Needed for
            // higher-order generic calls like `vec::map(addr(v), dbl)`
            // where `dbl` is a free function and Fn-shape unification
            // recovers the result-type parameter from `dbl`'s signature.
            if let Some(decl) = fns.get(name) {
                return TypeExpr::Fn {
                    is_unsafe: decl.is_unsafe,
                    params: decl.params.iter().map(|p| p.ty.clone()).collect(),
                    ret: Box::new(decl.return_type.clone()),
                };
            }
            TypeExpr::Named(name.clone())
        }
        // A struct literal `Foo { ... }` has type Named("Foo") (when
        // non-generic) — important so `vec::new(Foo { ... })` infers
        // `T=Foo` for an empty seed. For generic literals like
        // `Pair { ... }` we don't know the type args here; fall back
        // to a bare Named("Foo") which matches well enough that the
        // struct-mono pass picks up the actual instantiation.
        Expr::StructLit { name, .. } => TypeExpr::Named(name.clone()),
        // Look up a non-generic call's return type so `vec::new(make())`
        // can drive T-inference from the inner result. Generic callees
        // would need recursive inference here — skipped for v1 because
        // a generic call's `T` is usually fixed by other arguments
        // anyway, and full inference would risk infinite recursion.
        Expr::Call { callee, args, .. } => {
            // A method call `x.m(...)` is `Type_m(&x, ...)`.
            if let Expr::Field { base, field, .. } = callee.as_ref() {
                let recv = approx_expr_type(base, subst, env, structs, fns);
                return struct_name_of(&recv)
                    .and_then(|t| fns.get(&format!("{}_{}", t, field)))
                    .filter(|decl| decl.generics.is_empty())
                    .map_or(TypeExpr::Void, |decl| substitute(&decl.return_type, subst));
            }
            if let Expr::Ident { name, .. } = callee.as_ref()
                && let Some(decl) = fns.get(name)
            {
                if decl.generics.is_empty() {
                    return substitute(&decl.return_type, subst);
                }
                // A generic callee: infer its type arguments from the
                // arguments (a finite recursion over sub-expressions).
                let params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
                let type_args = infer_type_args(decl, args, &params, subst, env, structs, fns);
                let ret = substitute(&decl.return_type, &build_subst(&decl.generics, &type_args));
                return substitute(&ret, subst);
            }
            // A call through a function pointer.
            match approx_expr_type(callee, subst, env, structs, fns) {
                TypeExpr::Fn { ret, .. } => *ret,
                _ => TypeExpr::Void,
            }
        }
        // A range keeps the element type and always yields a slice,
        // including when the input is an array. Nested generic calls
        // need this before the outer argument types are unified.
        Expr::SubSlice { base, .. } => match approx_expr_type(base, subst, env, structs, fns) {
            TypeExpr::Slice(elem) | TypeExpr::Arr(elem, _) => TypeExpr::Slice(elem),
            _ => TypeExpr::Void,
        },
        // Indexing peels off the element type.
        Expr::At { base, .. } => match approx_expr_type(base, subst, env, structs, fns) {
            TypeExpr::Slice(inner) | TypeExpr::Arr(inner, _) => *inner,
            TypeExpr::Ref(inner)
            | TypeExpr::Mref(inner)
            | TypeExpr::Raw(inner)
            | TypeExpr::Rawm(inner) => match *inner {
                TypeExpr::Slice(elem) | TypeExpr::Arr(elem, _) => *elem,
                other => other,
            },
            _ => TypeExpr::Void,
        },
        Expr::Binary { op, lhs, rhs, .. } => {
            use crate::ast::BinOp;
            match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => TypeExpr::Primitive(PrimitiveType::Bool),
                // Both operands have the operator's type; a literal
                // adapts to the other side, so only trust a non-literal.
                _ => [lhs, rhs]
                    .into_iter()
                    .find(|e| !is_numeric_literal(e))
                    .map_or(TypeExpr::Void, |e| {
                        approx_expr_type(e, subst, env, structs, fns)
                    }),
            }
        }
        Expr::Unary { op, operand, .. } => match op {
            crate::ast::UnaryOp::Not => TypeExpr::Primitive(PrimitiveType::Bool),
            _ if is_numeric_literal(operand) => TypeExpr::Void,
            _ => approx_expr_type(operand, subst, env, structs, fns),
        },
        Expr::Some { value, .. } => {
            TypeExpr::Opt(Box::new(approx_expr_type(value, subst, env, structs, fns)))
        }
        Expr::None { ty, .. } => TypeExpr::Opt(Box::new(substitute(ty, subst))),
        Expr::Null { ty, .. } => substitute(ty, subst),
        Expr::Is { .. } | Expr::IsVariant { .. } => TypeExpr::Primitive(PrimitiveType::Bool),
        Expr::FloatFn { .. } => TypeExpr::Primitive(PrimitiveType::Bool),
        Expr::IntFn {
            op: crate::ast::IntFn::BitCast(ty),
            ..
        } => substitute(ty, subst),
        Expr::IntFn { args, .. } => approx_expr_type(&args[0], subst, env, structs, fns),
        Expr::UnwrapOr { value, .. } => match approx_expr_type(value, subst, env, structs, fns) {
            TypeExpr::Opt(inner) | TypeExpr::Res(inner, _) => *inner,
            _ => TypeExpr::Void,
        },
        _ => TypeExpr::Void,
    }
}

/// An expression that denotes a storage location, so `&` can be taken
/// of it in C.
fn is_place(e: &Expr) -> bool {
    match e {
        Expr::Ident { .. } | Expr::At { .. } | Expr::Deref { .. } => true,
        Expr::Field { base, .. } | Expr::Paren { inner: base, .. } => is_place(base),
        _ => false,
    }
}

/// An integer or float literal, possibly parenthesized or negated, whose
/// type comes from its context.
fn is_numeric_literal(e: &Expr) -> bool {
    match e {
        Expr::IntLit { .. } | Expr::FloatLit { .. } => true,
        Expr::Paren { inner, .. } => is_numeric_literal(inner),
        Expr::Unary { operand, .. } => is_numeric_literal(operand),
        _ => false,
    }
}

/// Types of the names an `if let` binds, in its then and else branches:
/// for `unwrap_checked` / `some(x)` / `ok(x)`, the payload of `expr`'s
/// `opt(T)` / `res(T, E)` and (for `res`) the error; for `err(e)`, the
/// other way round. `Void` when unknown.
fn if_let_binding_types<E: TyEnv>(
    pattern: crate::ast::LetPattern,
    expr: &Expr,
    subst: &HashMap<String, TypeExpr>,
    env: &E,
    structs: &HashMap<String, StructDecl>,
    fns: &HashMap<String, FnDecl>,
) -> (TypeExpr, TypeExpr) {
    match approx_expr_type(expr, subst, env, structs, fns) {
        TypeExpr::Opt(inner) => (*inner, TypeExpr::Void),
        TypeExpr::Res(ok, err) if pattern == crate::ast::LetPattern::Err => (*err, *ok),
        TypeExpr::Res(ok, err) => (*ok, *err),
        _ => (TypeExpr::Void, TypeExpr::Void),
    }
}

/// Run `f` with `name` bound to `ty` in `env`, then restore the outer
/// binding (if-let bindings are scoped to the `then` block). Issue #115:
/// without the binding, a method call on it was mangled from the
/// variable's name (`x_eq(...)`).
/// The binders of a `match` arm with their payload types (RFC 0011),
/// from the synthetic constructor `E_V` that [`collect_items_recursive`]
/// registers in `fns` for each payload variant.
fn arm_binders(
    pattern: &crate::ast::Pattern,
    scrutinee: &TypeExpr,
    fns: &HashMap<String, FnDecl>,
) -> Vec<(String, TypeExpr)> {
    let crate::ast::PatternKind::Variant {
        name,
        binders: Some(binders),
    } = &pattern.kind
    else {
        return Vec::new();
    };
    let Some(ctor) = fns.get(name) else {
        return Vec::new();
    };
    // A generic enum's payload types at the scrutinee's type arguments.
    let mut subst: HashMap<String, TypeExpr> = HashMap::new();
    if !ctor.generics.is_empty() {
        let params: Vec<String> = ctor.generics.iter().map(|p| p.name.clone()).collect();
        let scrutinee = match scrutinee {
            TypeExpr::Ref(t) | TypeExpr::Mref(t) => t.as_ref(),
            t => t,
        };
        unify_generic(&ctor.return_type, scrutinee, &params, &mut subst);
    }
    binders
        .iter()
        .zip(&ctor.params)
        .filter(|(b, _)| b.as_str() != "_")
        .map(|(b, p)| (b.clone(), substitute(&p.ty, &subst)))
        .collect()
}

/// Run `f` with each of `binders` bound in `env`, restoring it after.
fn with_bindings<R>(
    env: &mut HashMap<String, TypeExpr>,
    binders: &[(String, TypeExpr)],
    f: impl FnOnce(&mut HashMap<String, TypeExpr>) -> R,
) -> R {
    let saved = env.clone();
    for (n, t) in binders {
        env.insert(n.clone(), t.clone());
    }
    let r = f(env);
    *env = saved;
    r
}

/// A synthetic constructor function for each payload variant of `e`
/// (`E_V(_0: T0, ...) -> E`), so call-site inference types `E_V(..)`
/// like a call. Never emitted.
fn variant_ctors(e: &crate::ast::EnumDecl, module_path: &[String]) -> Vec<(String, FnDecl)> {
    let q = |n: &str| {
        if module_path.is_empty() {
            n.to_string()
        } else {
            format!("{}::{}", module_path.join("::"), n)
        }
    };
    e.variants
        .iter()
        .filter_map(|v| {
            let fields = v.fields.as_ref()?;
            let name = format!("{}_{}", e.name, v.name);
            // A generic enum's constructor is generic in its parameters:
            // `Opt2_Some2[T](_0: T) -> Opt2[T]`.
            let return_type = if e.generics.is_empty() {
                TypeExpr::Named(q(&e.name))
            } else {
                TypeExpr::NamedGeneric(
                    q(&e.name),
                    e.generics
                        .iter()
                        .map(|p| TypeExpr::Named(p.name.clone()))
                        .collect(),
                )
            };
            Some((
                q(&name),
                FnDecl {
                    is_pub: true,
                    is_unsafe: false,
                    name,
                    generics: e.generics.clone(),
                    params: fields
                        .iter()
                        .enumerate()
                        .map(|(i, t)| crate::ast::Param {
                            name: format!("_{}", i),
                            ty: t.clone(),
                            span: v.span.clone(),
                        })
                        .collect(),
                    return_type,
                    body: Block {
                        stmts: Vec::new(),
                        span: v.span.clone(),
                    },
                    span: v.span.clone(),
                    doc_comments: Vec::new(),
                    annotations: Vec::new(),
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    mem: None,
                    panics: None,
                    purity: None,
                    complexity: None,
                    is_test: false,
                    test_name: None,
                    test_domains: Vec::new(),
                    verify: None,
                    implements: None,
                    examples: Vec::new(),
                    decreases: None,
                },
            ))
        })
        .collect()
}

fn with_binding<R>(
    env: &mut HashMap<String, TypeExpr>,
    name: &str,
    ty: TypeExpr,
    f: impl FnOnce(&mut HashMap<String, TypeExpr>) -> R,
) -> R {
    let outer = env.insert(name.to_string(), ty);
    let r = f(env);
    match outer {
        Some(t) => env.insert(name.to_string(), t),
        None => env.remove(name),
    };
    r
}

/// Extract the underlying type-name string from a receiver type — handles
/// named types and built-in primitives, strips one level of `ref`/`mref`.
/// Used to mangle method calls into `Type_method` invocations.
fn struct_name_of(ty: &TypeExpr) -> Option<String> {
    match ty {
        TypeExpr::Named(n) => Some(n.clone()),
        TypeExpr::Primitive(p) => Some(format!("{:?}", p).to_lowercase()),
        TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => struct_name_of(inner),
        _ => None,
    }
}

/// Build a substitution from type-param-name to concrete TypeExpr.
fn build_subst(type_params: &[TypeParam], type_args: &[TypeExpr]) -> HashMap<String, TypeExpr> {
    type_params
        .iter()
        .zip(type_args.iter())
        .map(|(p, a)| (p.name.clone(), a.clone()))
        .collect()
}

/// Render a type expression as a short, deterministic C-identifier suffix.
fn mangle_type(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Primitive(p) => format!("{:?}", p).to_lowercase(),
        // A module's type is named by its path (`m::P`), not a C identifier.
        TypeExpr::Named(n) => n.replace("::", "__"),
        TypeExpr::NamedGeneric(n, args) => {
            let inner: Vec<String> = args.iter().map(mangle_type).collect();
            format!("{}_{}", n.replace("::", "__"), inner.join("_"))
        }
        TypeExpr::Ref(inner) => format!("ref_{}", mangle_type(inner)),
        TypeExpr::Mref(inner) => format!("mref_{}", mangle_type(inner)),
        TypeExpr::Raw(inner) => format!("raw_{}", mangle_type(inner)),
        TypeExpr::Rawm(inner) => format!("rawm_{}", mangle_type(inner)),
        TypeExpr::Own(inner) => format!("own_{}", mangle_type(inner)),
        TypeExpr::Slice(inner) => format!("slice_{}", mangle_type(inner)),
        TypeExpr::Arr(inner, _) => format!("arr_{}", mangle_type(inner)),
        TypeExpr::Opt(inner) => format!("opt_{}", mangle_type(inner)),
        TypeExpr::Untrusted(inner) => mangle_type(inner),
        TypeExpr::Res(t, e) => format!("res_{}_{}", mangle_type(t), mangle_type(e)),
        TypeExpr::Fn { .. } => "fn".to_string(),
        TypeExpr::Void => "void".to_string(),
        TypeExpr::Infer => "infer".to_string(),
    }
}

fn mangled_name(fn_name: &str, type_args: &[TypeExpr]) -> String {
    let suffix: Vec<String> = type_args.iter().map(mangle_type).collect();
    // Replace `::` with `__` so qualified call sites like
    // `vec::len(...)` produce a valid C identifier (`vec__len_i32`).
    // The same substitution applies to the lifted fn name so both
    // sides agree.
    let cleaned = fn_name.replace("::", "__");
    format!("{}_{}", cleaned, suffix.join("_"))
}

/// Produce the specialized FnDecl for an instantiation.
fn specialize_fn(
    generic_fn: &FnDecl,
    mangled: &str,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
) -> FnDecl {
    let mut env: HashMap<String, TypeExpr> = ctx.consts.clone();
    for p in &generic_fn.params {
        env.insert(p.name.clone(), substitute(&p.ty, subst));
    }
    let mut drop_stack: Vec<Vec<DropEntry>> = Vec::new();
    FnDecl {
        is_pub: generic_fn.is_pub,
        is_unsafe: generic_fn.is_unsafe,
        name: mangled.to_string(),
        generics: Vec::new(),
        doc_comments: generic_fn.doc_comments.clone(),
        annotations: generic_fn.annotations.clone(),
        requires: generic_fn.requires.clone(),
        ensures: generic_fn.ensures.clone(),
        params: generic_fn
            .params
            .iter()
            .map(|p| Param {
                name: p.name.clone(),
                ty: substitute(&p.ty, subst),
                span: p.span.clone(),
            })
            .collect(),
        return_type: substitute(&generic_fn.return_type, subst),
        body: rewrite_block(&generic_fn.body, subst, ctx, &mut env, &mut drop_stack),
        span: generic_fn.span.clone(),
        mem: generic_fn.mem.clone(),
        panics: generic_fn.panics.clone(),
        purity: generic_fn.purity.clone(),
        complexity: generic_fn.complexity.clone(),
        is_test: generic_fn.is_test,
        test_name: generic_fn.test_name.clone(),
        test_domains: generic_fn.test_domains.clone(),
        verify: generic_fn.verify,
        implements: generic_fn.implements.clone(),
        examples: generic_fn.examples.clone(),
        decreases: generic_fn.decreases.clone(),
    }
}

/// Pass-through for a non-generic FnDecl with rewritten call sites.
fn rewrite_fn(f: &FnDecl, subst: &HashMap<String, TypeExpr>, ctx: &MonoCtx) -> FnDecl {
    // An empty body (one a build elides, RFC 0015) has nothing to
    // rewrite: no scope is set up for it.
    let mut env: HashMap<String, TypeExpr> = if f.body.stmts.is_empty() {
        HashMap::new()
    } else {
        ctx.consts.clone()
    };
    if !f.body.stmts.is_empty() {
        for p in &f.params {
            env.insert(p.name.clone(), substitute(&p.ty, subst));
        }
    }
    let mut drop_stack: Vec<Vec<DropEntry>> = Vec::new();
    FnDecl {
        is_pub: f.is_pub,
        is_unsafe: f.is_unsafe,
        name: f.name.clone(),
        generics: f.generics.clone(),
        doc_comments: f.doc_comments.clone(),
        annotations: f.annotations.clone(),
        requires: f.requires.clone(),
        ensures: f.ensures.clone(),
        params: f.params.clone(),
        return_type: f.return_type.clone(),
        body: rewrite_block(&f.body, subst, ctx, &mut env, &mut drop_stack),
        span: f.span.clone(),
        mem: f.mem.clone(),
        panics: f.panics.clone(),
        purity: f.purity.clone(),
        complexity: f.complexity.clone(),
        is_test: f.is_test,
        test_name: f.test_name.clone(),
        test_domains: f.test_domains.clone(),
        verify: f.verify,
        implements: f.implements.clone(),
        examples: f.examples.clone(),
        decreases: f.decreases.clone(),
    }
}

/// One variable in a scope that may need a Drop call on exit.
#[derive(Debug, Clone)]
struct DropEntry {
    name: String,
    ty: TypeExpr,
}

/// Construct a `Stmt::Expr` invoking `T_drop(addr(name))` for one variable.
fn make_drop_call(entry: &DropEntry, span: &crate::ast::Span) -> Stmt {
    let type_name = struct_name_of(&entry.ty).expect("DropEntry must carry a nameable type");
    let drop_fn = format!("{}_drop", type_name);
    let receiver = Expr::Addr {
        operand: Box::new(Expr::Ident {
            name: entry.name.clone(),
            span: span.clone(),
        }),
        span: span.clone(),
    };
    Stmt::Expr {
        expr: Expr::Call {
            callee: Box::new(Expr::Ident {
                name: drop_fn,
                span: span.clone(),
            }),
            args: vec![receiver],
            span: span.clone(),
        },
        span: span.clone(),
    }
}

/// Filter a scope to only the entries whose types implement `Drop`, then
/// emit calls in reverse declaration order (last-declared dropped first).
fn drops_for_scope(scope: &[DropEntry], ctx: &MonoCtx, span: &crate::ast::Span) -> Vec<Stmt> {
    scope
        .iter()
        .rev()
        .filter(|e| {
            struct_name_of(&e.ty)
                .map(|n| {
                    ctx.trait_impls
                        .get(&n)
                        .map(|s| s.contains("Drop"))
                        .unwrap_or(false)
                })
                .unwrap_or(false)
        })
        .map(|e| make_drop_call(e, span))
        .collect()
}

/// Drops for every scope currently on the stack, innermost first. Used at
/// `return` statements to clean up the entire active stack before exit.
fn drops_for_all_scopes(
    stack: &[Vec<DropEntry>],
    ctx: &MonoCtx,
    span: &crate::ast::Span,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    for scope in stack.iter().rev() {
        out.extend(drops_for_scope(scope, ctx, span));
    }
    out
}

/// Does this statement end the current block — meaning the end-of-block
/// drop pass should be skipped because control flow has transferred out?
fn is_terminator(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => true,
        // A Block whose last statement is itself a terminator (because we
        // wrapped `[drops..., return]` into one) also terminates.
        Stmt::Block(b) => b.stmts.last().is_some_and(is_terminator),
        _ => false,
    }
}

fn rewrite_block(
    block: &Block,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
    drop_stack: &mut Vec<Vec<DropEntry>>,
) -> Block {
    if block.stmts.is_empty() {
        return block.clone();
    }
    // A function owns its environment and discards it on return. Nested
    // blocks must restore their parent's bindings, including shadowed ones.
    let saved = (!drop_stack.is_empty()).then(|| env.clone());
    drop_stack.push(Vec::new());

    let mut stmts: Vec<Stmt> = block
        .stmts
        .iter()
        .map(|s| rewrite_stmt(s, subst, ctx, env, drop_stack))
        .collect();

    // Append end-of-block drops only if control flow falls through.
    if !stmts.last().is_some_and(is_terminator) {
        let scope = drop_stack.last().expect("scope pushed");
        let drops = drops_for_scope(scope, ctx, &block.span);
        stmts.extend(drops);
    }

    drop_stack.pop();
    if let Some(saved) = saved {
        *env = saved;
    }
    Block {
        stmts,
        span: block.span.clone(),
    }
}

fn rewrite_stmt(
    stmt: &Stmt,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
    drop_stack: &mut Vec<Vec<DropEntry>>,
) -> Stmt {
    match stmt {
        Stmt::Let {
            name,
            ty,
            init,
            span,
        } => {
            let new_init = rewrite_expr(init, subst, ctx, env);
            let new_ty = substitute(ty, subst);
            env.insert(name.clone(), new_ty.clone());
            // Track this binding for end-of-scope and return-path drops.
            if let Some(scope) = drop_stack.last_mut() {
                scope.push(DropEntry {
                    name: name.clone(),
                    ty: new_ty.clone(),
                });
            }
            Stmt::Let {
                name: name.clone(),
                ty: new_ty,
                init: new_init,
                span: span.clone(),
            }
        }
        Stmt::Assign { lhs, rhs, span } => Stmt::Assign {
            lhs: rewrite_expr(lhs, subst, ctx, env),
            rhs: rewrite_expr(rhs, subst, ctx, env),
            span: span.clone(),
        },
        Stmt::If {
            cond,
            then_block,
            else_block,
            span,
        } => Stmt::If {
            cond: rewrite_expr(cond, subst, ctx, env),
            then_block: rewrite_block(then_block, subst, ctx, env, drop_stack),
            else_block: else_block
                .as_ref()
                .map(|e| rewrite_else(e, subst, ctx, env, drop_stack)),
            span: span.clone(),
        },
        Stmt::Match {
            scrutinee,
            arms,
            if_let,
            span,
        } => Stmt::Match {
            scrutinee: rewrite_expr(scrutinee, subst, ctx, env),
            arms: arms
                .iter()
                .map(|arm| {
                    let scr_ty =
                        approx_expr_type(scrutinee, subst, env, &ctx.all_structs, &ctx.all_fns);
                    let binders = arm_binders(&arm.pattern, &scr_ty, &ctx.all_fns);
                    crate::ast::MatchArm {
                        pattern: arm.pattern.clone(),
                        body: with_bindings(env, &binders, |env| {
                            rewrite_block(&arm.body, subst, ctx, env, drop_stack)
                        }),
                        span: arm.span.clone(),
                    }
                })
                .collect(),
            if_let: *if_let,
            span: span.clone(),
        },
        Stmt::IfLet {
            pattern,
            name,
            expr,
            then_block,
            else_name,
            else_block,
            span,
        } => {
            let (ty, else_ty) =
                if_let_binding_types(*pattern, expr, subst, env, &ctx.all_structs, &ctx.all_fns);
            Stmt::IfLet {
                pattern: *pattern,
                name: name.clone(),
                else_name: else_name.clone(),
                expr: rewrite_expr(expr, subst, ctx, env),
                then_block: with_binding(env, name, ty, |env| {
                    rewrite_block(then_block, subst, ctx, env, drop_stack)
                }),
                else_block: else_block.as_ref().map(|b| match else_name {
                    Some(n) => with_binding(env, n, else_ty, |env| {
                        rewrite_block(b, subst, ctx, env, drop_stack)
                    }),
                    None => rewrite_block(b, subst, ctx, env, drop_stack),
                }),
                span: span.clone(),
            }
        }
        Stmt::While {
            cond,
            body,
            invariants,
            decreases,
            span,
        } => Stmt::While {
            cond: rewrite_expr(cond, subst, ctx, env),
            invariants: invariants
                .iter()
                .map(|e| rewrite_expr(e, subst, ctx, env))
                .collect(),
            decreases: decreases
                .as_ref()
                .map(|d| d.map_exprs(|e| rewrite_expr(e, subst, ctx, env))),
            body: rewrite_block(body, subst, ctx, env, drop_stack),
            span: span.clone(),
        },
        Stmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            decreases,
            span,
        } => Stmt::For {
            init: init.as_ref().map(|i| rewrite_for_init(i, subst, ctx, env)),
            cond: cond.as_ref().map(|c| rewrite_expr(c, subst, ctx, env)),
            step: step.as_ref().map(|s| rewrite_for_step(s, subst, ctx, env)),
            invariants: invariants
                .iter()
                .map(|e| rewrite_expr(e, subst, ctx, env))
                .collect(),
            decreases: decreases
                .as_ref()
                .map(|d| d.map_exprs(|e| rewrite_expr(e, subst, ctx, env))),
            body: rewrite_block(body, subst, ctx, env, drop_stack),
            span: span.clone(),
        },
        Stmt::Switch {
            expr,
            cases,
            default,
            span,
        } => Stmt::Switch {
            expr: rewrite_expr(expr, subst, ctx, env),
            cases: cases
                .iter()
                .map(|c| Case {
                    value: c.value.clone(),
                    stmts: c
                        .stmts
                        .iter()
                        .map(|s| rewrite_stmt(s, subst, ctx, env, drop_stack))
                        .collect(),
                    span: c.span.clone(),
                })
                .collect(),
            default: default.as_ref().map(|stmts| {
                stmts
                    .iter()
                    .map(|s| rewrite_stmt(s, subst, ctx, env, drop_stack))
                    .collect()
            }),
            span: span.clone(),
        },
        Stmt::Return { value, span, tail } => {
            // Drop every variable in every currently-active scope before
            // returning. Wrap the result in `Stmt::Block` only when at
            // least one drop is actually emitted so we don't introduce a
            // gratuitous C-level scope for the no-drops case.
            let new_return = Stmt::Return {
                value: value.as_ref().map(|e| rewrite_expr(e, subst, ctx, env)),
                span: span.clone(),
                tail: *tail,
            };
            let drops = drops_for_all_scopes(drop_stack, ctx, span);
            if drops.is_empty() {
                new_return
            } else {
                let mut stmts = drops;
                stmts.push(new_return);
                Stmt::Block(Block {
                    stmts,
                    span: span.clone(),
                })
            }
        }
        Stmt::Defer { body, span } => Stmt::Defer {
            body: rewrite_block(body, subst, ctx, env, drop_stack),
            span: span.clone(),
        },
        Stmt::Unsafe { body, span } => Stmt::Unsafe {
            body: rewrite_block(body, subst, ctx, env, drop_stack),
            span: span.clone(),
        },
        Stmt::Block(b) => Stmt::Block(rewrite_block(b, subst, ctx, env, drop_stack)),
        Stmt::Expr { expr, span } => Stmt::Expr {
            expr: rewrite_expr(expr, subst, ctx, env),
            span: span.clone(),
        },
        Stmt::Discard { expr, span } => Stmt::Discard {
            expr: rewrite_expr(expr, subst, ctx, env),
            span: span.clone(),
        },
        Stmt::Assert { cond, span } => Stmt::Assert {
            cond: rewrite_expr(cond, subst, ctx, env),
            span: span.clone(),
        },
        Stmt::GhostLet {
            name,
            ty,
            init,
            span,
        } => {
            let init = rewrite_expr(init, subst, ctx, env);
            let ty = substitute(ty, subst);
            env.insert(name.clone(), ty.clone());
            Stmt::GhostLet {
                name: name.clone(),
                ty,
                init,
                span: span.clone(),
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => stmt.clone(),
    }
}

fn rewrite_else(
    br: &ElseBranch,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
    drop_stack: &mut Vec<Vec<DropEntry>>,
) -> ElseBranch {
    match br {
        ElseBranch::ElseIf(s) => {
            ElseBranch::ElseIf(Box::new(rewrite_stmt(s, subst, ctx, env, drop_stack)))
        }
        ElseBranch::Else(b) => ElseBranch::Else(rewrite_block(b, subst, ctx, env, drop_stack)),
    }
}

fn rewrite_for_init(
    fi: &ForInit,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
) -> ForInit {
    match fi {
        ForInit::Let { name, ty, init } => {
            let new_init = rewrite_expr(init, subst, ctx, env);
            let new_ty = substitute(ty, subst);
            env.insert(name.clone(), new_ty.clone());
            ForInit::Let {
                name: name.clone(),
                ty: new_ty,
                init: new_init,
            }
        }
        ForInit::Assign { lhs, rhs } => ForInit::Assign {
            lhs: rewrite_expr(lhs, subst, ctx, env),
            rhs: rewrite_expr(rhs, subst, ctx, env),
        },
        ForInit::Call(e) => ForInit::Call(rewrite_expr(e, subst, ctx, env)),
    }
}

fn rewrite_for_step(
    fs: &ForStep,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
) -> ForStep {
    match fs {
        ForStep::Assign { lhs, rhs } => ForStep::Assign {
            lhs: rewrite_expr(lhs, subst, ctx, env),
            rhs: rewrite_expr(rhs, subst, ctx, env),
        },
        ForStep::Call(e) => ForStep::Call(rewrite_expr(e, subst, ctx, env)),
    }
}

fn rewrite_expr(
    expr: &Expr,
    subst: &HashMap<String, TypeExpr>,
    ctx: &MonoCtx,
    env: &mut HashMap<String, TypeExpr>,
) -> Expr {
    match expr {
        // Method-call rewrite: `x.method(args)` (stage 1.0). The receiver's
        // type, looked up in `env`, names the struct the method belongs to.
        // We emit `Type_method(&x, args)` (auto-addressing when the receiver
        // is a value type, passing through when it is already a reference).
        Expr::Call { callee, args, span } if matches!(callee.as_ref(), Expr::Field { .. }) => {
            if let Expr::Field {
                base,
                field,
                span: field_span,
            } = callee.as_ref()
            {
                let rewritten_base = rewrite_expr(base, subst, ctx, env);
                let rewritten_args: Vec<Expr> = args
                    .iter()
                    .map(|a| rewrite_expr(a, subst, ctx, env))
                    .collect();

                let recv_ty = approx_expr_type(base, subst, env, &ctx.all_structs, &ctx.all_fns);
                let method_fn = struct_name_of(&recv_ty)
                    .map(|type_name| format!("{}_{}", type_name, field))
                    .filter(|f| ctx.all_fns.contains_key(f));
                if let Some(method_fn) = method_fn {
                    let by_value = !matches!(recv_ty, TypeExpr::Ref(_) | TypeExpr::Mref(_));
                    if by_value && !is_place(base) {
                        // `&` of a temporary is not C.
                        ctx.rewrite_errors
                            .borrow_mut()
                            .push(CompileError::type_error_with_hint(
                                format!("cannot call method `{}` on a temporary value", field),
                                field_span.clone(),
                                ctx.source,
                                "bind the value to a variable first (`let x: T = ...;`) and call \
                                 the method on that",
                            ));
                    }
                    // Auto-address value-typed receivers so the call
                    // matches `fn method(self: ref(Self), …)`.
                    let receiver = match &recv_ty {
                        TypeExpr::Ref(_) | TypeExpr::Mref(_) => rewritten_base,
                        _ => Expr::Addr {
                            operand: Box::new(rewritten_base),
                            span: field_span.clone(),
                        },
                    };
                    let mut new_args = Vec::with_capacity(rewritten_args.len() + 1);
                    new_args.push(receiver);
                    new_args.extend(rewritten_args);
                    return Expr::Call {
                        callee: Box::new(Expr::Ident {
                            name: method_fn,
                            span: field_span.clone(),
                        }),
                        args: new_args,
                        span: span.clone(),
                    };
                }
                // Typecheck accepted the call, but this pass couldn't
                // work out the receiver's type: report it rather than
                // emit a call to a function that doesn't exist.
                ctx.rewrite_errors
                    .borrow_mut()
                    .push(CompileError::type_error_with_hint(
                        format!(
                            "cannot determine the type of the receiver of method `{}`",
                            field
                        ),
                        field_span.clone(),
                        ctx.source,
                        "bind the receiver to a variable with an explicit type first \
                         (`let x: T = ...;`), or call the method as `Type_method(addr(x), ...)`",
                    ));
                return Expr::Call {
                    callee: Box::new(Expr::Field {
                        base: Box::new(rewritten_base),
                        field: field.clone(),
                        span: field_span.clone(),
                    }),
                    args: rewritten_args,
                    span: span.clone(),
                };
            }
            unreachable!("matched but not Field")
        }
        Expr::Call { callee, args, span } => {
            let rewritten_args: Vec<Expr> = args
                .iter()
                .map(|a| rewrite_expr(a, subst, ctx, env))
                .collect();
            let new_callee = if let Expr::Ident {
                name,
                span: id_span,
            } = callee.as_ref()
            {
                // Mirror collect_in_expr: look up the callee in `generic_fns`
                // directly so mod-internal generic calls (e.g.
                // `vec::new` -> `vec::with_capacity`) rewrite correctly.
                let candidate = pick_candidate_for_call(
                    &ctx.generic_fns,
                    name,
                    args,
                    subst,
                    env,
                    &ctx.all_structs,
                    &ctx.all_fns,
                );
                match candidate.as_ref() {
                    Some(generic_fn) if !generic_fn.generics.is_empty() => {
                        let generic_params: Vec<String> =
                            generic_fn.generics.iter().map(|p| p.name.clone()).collect();
                        let type_args = infer_type_args(
                            generic_fn,
                            args,
                            &generic_params,
                            subst,
                            env,
                            &ctx.all_structs,
                            &ctx.all_fns,
                        );
                        Box::new(Expr::Ident {
                            name: mangled_name(name, &type_args),
                            span: id_span.clone(),
                        })
                    }
                    _ => callee.clone(),
                }
            } else {
                Box::new(rewrite_expr(callee, subst, ctx, env))
            };
            Expr::Call {
                callee: new_callee,
                args: rewritten_args,
                span: span.clone(),
            }
        }
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op: *op,
            lhs: Box::new(rewrite_expr(lhs, subst, ctx, env)),
            rhs: Box::new(rewrite_expr(rhs, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op: *op,
            operand: Box::new(rewrite_expr(operand, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Paren { inner, span } => Expr::Paren {
            inner: Box::new(rewrite_expr(inner, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Field { base, field, span } => Expr::Field {
            base: Box::new(rewrite_expr(base, subst, ctx, env)),
            field: field.clone(),
            span: span.clone(),
        },
        Expr::Addr { operand, span } => Expr::Addr {
            operand: Box::new(rewrite_expr(operand, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::AddrM { operand, span } => Expr::AddrM {
            operand: Box::new(rewrite_expr(operand, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Deref { operand, span } => Expr::Deref {
            operand: Box::new(rewrite_expr(operand, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::At { base, index, span } => Expr::At {
            base: Box::new(rewrite_expr(base, subst, ctx, env)),
            index: Box::new(rewrite_expr(index, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Cast { ty, expr: e, span } => Expr::Cast {
            ty: substitute(ty, subst),
            expr: Box::new(rewrite_expr(e, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::SizeOf { ty, span } => Expr::SizeOf {
            ty: substitute(ty, subst),
            span: span.clone(),
        },
        Expr::None { ty, span } => Expr::None {
            ty: substitute(ty, subst),
            span: span.clone(),
        },
        Expr::Null { ty, span } => Expr::Null {
            ty: substitute(ty, subst),
            span: span.clone(),
        },
        Expr::Some { value, span } => Expr::Some {
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Ok { value, span } => Expr::Ok {
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Err { value, span } => Expr::Err {
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::Is { tag, value, span } => Expr::Is {
            tag: *tag,
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::IsVariant {
            value,
            variant,
            span,
        } => Expr::IsVariant {
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            variant: variant.clone(),
            span: span.clone(),
        },
        Expr::FloatFn { op, value, span } => Expr::FloatFn {
            op: op.clone(),
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::UnwrapOr {
            value,
            default,
            span,
        } => Expr::UnwrapOr {
            value: Box::new(rewrite_expr(value, subst, ctx, env)),
            default: Box::new(rewrite_expr(default, subst, ctx, env)),
            span: span.clone(),
        },
        Expr::IntFn { op, args, span } => Expr::IntFn {
            op: match op {
                crate::ast::IntFn::BitCast(ty) => crate::ast::IntFn::BitCast(substitute(ty, subst)),
                other => other.clone(),
            },
            args: args
                .iter()
                .map(|a| rewrite_expr(a, subst, ctx, env))
                .collect(),
            span: span.clone(),
        },
        Expr::StructLit { name, fields, span } => Expr::StructLit {
            name: name.clone(),
            fields: fields
                .iter()
                .map(|f| FieldInit {
                    name: f.name.clone(),
                    value: rewrite_expr(&f.value, subst, ctx, env),
                    span: f.span.clone(),
                })
                .collect(),
            span: span.clone(),
        },
        Expr::Ident { .. }
        | Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. }
        | Expr::CStr { .. }
        | Expr::Bytes { .. } => expr.clone(),
        q @ Expr::Quant { .. } => q
            .map_quant(|x| rewrite_expr(x, subst, ctx, env))
            .expect("a quantifier"),
        e @ (Expr::ArrayLit { .. } | Expr::SubSlice { .. }) => {
            e.map_children(|x| rewrite_expr(x, subst, ctx, env))
        }
        Expr::Closure { .. } => unreachable!("Closure should have been lifted by desugar"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashmap_only_specializes_the_prelude_str() {
        let src = "mod custom { struct Str { id: i32 } }";
        let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
        let mut file = crate::parser::Parser::new(&tokens, src, "custom.fc")
            .parse_file()
            .unwrap();
        file.items.extend(crate::prelude::prelude_items());
        let symbols = SymbolTable::new();
        let ctx = MonoCtx::new(&file, &symbols, src);
        assert_eq!(ctx.all_structs["custom::Str"].name, "Str");
        assert!(
            ctx.hashmap_hasher(&[TypeExpr::Named("custom::Str".into())])
                .is_none()
        );
        assert_eq!(
            ctx.hashmap_hasher(&[TypeExpr::Named("Str".into())]),
            Some("hashmap::hm_str_hash")
        );
    }

    #[test]
    fn mangled_name_basic() {
        let n = mangled_name("id", &[TypeExpr::Primitive(PrimitiveType::I32)]);
        assert_eq!(n, "id_i32");
    }

    #[test]
    fn mangled_name_multi() {
        let n = mangled_name(
            "pair",
            &[
                TypeExpr::Primitive(PrimitiveType::I32),
                TypeExpr::Primitive(PrimitiveType::F64),
            ],
        );
        assert_eq!(n, "pair_i32_f64");
    }
}
