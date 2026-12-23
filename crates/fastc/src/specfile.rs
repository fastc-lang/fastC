//! Spec files (`specs/*.fcs`) and `@implements` (#24).
//!
//! A project may keep its specifications apart from the code that
//! implements them. A spec file holds `spec fn` declarations (contracts
//! and a signature, no body) and type aliases, and nothing else: it can't
//! import, so a spec never depends on `src/`:
//!
//! ```text
//! // specs/math.fcs
//! @requires(lo <= hi)
//! @ensures((result >= lo) && (result <= hi))
//! spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
//! ```
//!
//! A function in `src/` implements a spec with `@implements(math::clamp)`
//! (the spec file's path under `specs/`, then the spec's name). Binding
//! ([`bind`]) checks that the function has the spec's signature, then adds
//! the spec's contracts to the function's own, so every later pass (type
//! checking, discharge, the V3 gate, the runtime checks) treats them as
//! the function's contracts. An implementation may add `@ensures` (a
//! stronger promise) and `@requires` the spec's already imply, never a
//! `@requires` that would reject an input the spec accepts. Any number of
//! functions may implement one spec.
//!
//! A refined alias in a spec signature (`type Pos = i32 where self > 0;`)
//! is part of the contract: on a parameter it adds a `@requires`, on the
//! return type an `@ensures`. Implementations write the base type.
//!
//! The approval gate (#62) lives in [`crate::specgate`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::ast::{Expr, File, FnDecl, Item, Param, Span, TypeAliasDecl, TypeExpr};
use crate::diag::CompileError;
use crate::diag::files::{SourceFiles, shift_tokens};
use crate::lexer::{Lexer, strip_comments};
use crate::parser::Parser;

/// The directory, under the project root, that holds spec files.
pub const SPEC_DIR: &str = "specs";

/// The spec file extension.
pub const SPEC_EXT: &str = "fcs";

/// Parse a spec file on its own (spans start at 0).
pub fn parse(source: &str, filename: &str) -> Result<File, CompileError> {
    let tokens = strip_comments(Lexer::new(source).collect());
    Parser::new(&tokens, source, filename).parse_spec_file()
}

/// One loaded spec file.
#[derive(Debug, Clone)]
pub struct SpecFile {
    /// Path relative to the project root, with `/` separators
    /// (`specs/math.fcs`).
    pub path: String,
    /// The spec module: the path under `specs/` without the extension
    /// (`specs/net/port.fcs` is `net::port`).
    pub module: Vec<String>,
    /// The parsed items: `spec fn`s (empty bodies) and type aliases.
    pub file: File,
    /// The file's text.
    pub text: String,
}

impl SpecFile {
    /// `net::port`.
    pub fn module_name(&self) -> String {
        self.module.join("::")
    }

    /// The `spec fn`s, in source order.
    pub fn functions(&self) -> impl Iterator<Item = &FnDecl> {
        self.file.items.iter().filter_map(|i| match i {
            Item::Fn(f) => Some(f),
            _ => None,
        })
    }

    /// The type aliases, in source order.
    pub fn aliases(&self) -> impl Iterator<Item = &TypeAliasDecl> {
        self.file.items.iter().filter_map(|i| match i {
            Item::TypeAlias(a) => Some(a),
            _ => None,
        })
    }

    /// The full name of an item of this file: `module::name`.
    pub fn qualify(&self, name: &str) -> String {
        format!("{}::{}", self.module_name(), name)
    }
}

/// Every spec file of a project.
#[derive(Debug, Clone, Default)]
pub struct SpecSet {
    /// Sorted by path.
    pub files: Vec<SpecFile>,
}

impl SpecSet {
    /// Load `<root>/specs/**/*.fcs`, parsing each file at its own base
    /// offset in `files` so diagnostics and runtime messages for spec
    /// clauses name the spec file. An empty set when there is no `specs/`.
    pub fn load(root: &Path, files: &mut SourceFiles) -> Result<Self, CompileError> {
        let mut out = Vec::new();
        for path in spec_paths(root) {
            let rel = relative(root, &path);
            let module = module_of(&rel).map_err(|why| {
                CompileError::parse_with_hint(
                    format!("bad spec file name {}: {}", rel, why),
                    0..0,
                    "",
                    "spec file names are identifiers: `specs/net/port.fcs` is the spec module \
                     `net::port`",
                )
            })?;
            let text = std::fs::read_to_string(&path).map_err(|e| {
                CompileError::parse(format!("failed to read {}: {}", rel, e), 0..0, "")
            })?;
            let base = files.next_module_base();
            let mut tokens = strip_comments(Lexer::new(&text).collect());
            shift_tokens(&mut tokens, base);
            let parsed = Parser::new(&tokens, &text, &rel)
                .with_base(base)
                .parse_spec_file();
            files.add(base, rel.clone(), text.clone());
            let file = parsed.map_err(|e| e.relocate(files))?;
            out.push(SpecFile {
                path: rel,
                module,
                file,
                text,
            });
        }
        let set = SpecSet { files: out };
        set.validate().map_err(|e| e.relocate(files))?;
        Ok(set)
    }

    /// [`Self::load`] with its own file table: errors are already
    /// relocated to the spec file they belong to.
    pub fn load_detached(root: &Path) -> Result<Self, CompileError> {
        let mut files = SourceFiles::default();
        Self::load(root, &mut files)
    }

    /// No spec files.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The spec `path` names (`a::b::name`).
    pub fn find(&self, path: &[String]) -> Option<(&SpecFile, &FnDecl)> {
        let (name, module) = path.split_last()?;
        let sf = self.files.iter().find(|f| f.module == module)?;
        let f = sf.functions().find(|f| &f.name == name)?;
        Some((sf, f))
    }

    /// Every `spec fn`, as (full name, file, declaration), sorted by name.
    pub fn specs(&self) -> Vec<(String, &SpecFile, &FnDecl)> {
        let mut out: Vec<_> = self
            .files
            .iter()
            .flat_map(|sf| sf.functions().map(move |f| (sf.qualify(&f.name), sf, f)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// One warning per spec file whose module has the name of a prelude
    /// module (`specs/base64.fcs`, #308). `@implements(base64::f)` names
    /// the spec, but in code `base64::f` is the prelude's function, so a
    /// reader (or an agent) can take one for the other.
    pub fn prelude_shadow_warnings(&self) -> Vec<String> {
        if self.files.is_empty() {
            return Vec::new();
        }
        let prelude: BTreeSet<String> = crate::prelude::prelude_items()
            .into_iter()
            .filter_map(|i| match i {
                Item::Mod(m) => Some(m.name),
                _ => None,
            })
            .collect();
        self.files
            .iter()
            .filter(|f| f.module.first().is_some_and(|m| prelude.contains(m)))
            .map(|f| {
                let m = &f.module[0];
                format!(
                    "spec file {} has the name of the prelude module `{m}`: \
                     `@implements({m}::...)` names the spec, but `{m}::...` in code is the \
                     prelude's; rename the file (e.g. {}/{m}_spec.{})",
                    f.path, SPEC_DIR, SPEC_EXT
                )
            })
            .collect()
    }

    /// Per-file checks ([`validate_file`]) for every file.
    fn validate(&self) -> Result<(), CompileError> {
        let errors: Vec<CompileError> = self.files.iter().flat_map(validate_file).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(CompileError::multiple(errors))
        }
    }
}

/// Per-file checks: unique names, types the spec itself declares,
/// refined aliases only where their predicate can become a contract.
fn validate_file(sf: &SpecFile) -> Vec<CompileError> {
    let mut errors = Vec::new();
    let src = sf.text.as_str();
    let mut seen: BTreeMap<&str, &Span> = BTreeMap::new();
    for item in &sf.file.items {
        let (name, span) = match item {
            Item::Fn(f) => (f.name.as_str(), &f.span),
            Item::TypeAlias(a) => (a.name.as_str(), &a.span),
            _ => continue,
        };
        if seen.insert(name, span).is_some() {
            errors.push(CompileError::resolve_with_hint(
                format!("`{}` is declared twice in {}", name, sf.path),
                span.clone(),
                src,
                "each spec and type in a spec file needs its own name",
            ));
        }
    }
    let aliases = alias_map(sf);
    for a in sf.aliases() {
        if let Err(why) = expand_type(&a.ty, &aliases, &mut Vec::new(), true) {
            errors.push(CompileError::resolve_with_hint(
                format!("in type `{}`: {}", a.name, why),
                a.span.clone(),
                src,
                TYPE_HINT,
            ));
        }
    }
    for f in sf.functions() {
        match expand(sf, f) {
            Err(why) => errors.push(CompileError::resolve_with_hint(
                format!("in spec `{}`: {}", sf.qualify(&f.name), why),
                f.span.clone(),
                src,
                TYPE_HINT,
            )),
            Ok(exp) => errors.extend(opaque_reads(sf, f, &exp)),
        }
    }
    errors
}

/// A clause of `f` that looks inside a parameter or result of an opaque
/// type (RFC 0017): its fields are the implementation's business.
fn opaque_reads(sf: &SpecFile, f: &FnDecl, exp: &Expanded) -> Vec<CompileError> {
    let mut hidden: BTreeSet<&str> = exp
        .params
        .iter()
        .filter(|p| mentions_opaque(&p.ty))
        .map(|p| p.name.as_str())
        .collect();
    if mentions_opaque(&exp.return_type) {
        hidden.insert("result");
    }
    if hidden.is_empty() {
        return Vec::new();
    }
    fn root(e: &Expr) -> Option<&str> {
        match e {
            Expr::Ident { name, .. } => Some(name),
            Expr::Paren { inner, .. } => root(inner),
            Expr::Deref { operand, .. } | Expr::Addr { operand, .. } => root(operand),
            _ => None,
        }
    }
    let mut out = Vec::new();
    for clause in f.requires.iter().chain(&f.ensures).chain(&f.examples) {
        let mut todo = vec![clause];
        while let Some(e) = todo.pop() {
            if let Expr::Field { base, span, .. } | Expr::At { base, span, .. } = e
                && let Some(name) = root(base)
                && hidden.contains(name)
            {
                out.push(CompileError::resolve_with_hint(
                    format!(
                        "in spec `{}`: `{}` has an opaque type, so a spec can't read its \
                         fields",
                        sf.qualify(&f.name),
                        name
                    ),
                    span.clone(),
                    &sf.text,
                    "an opaque type (`type Store;`) is defined by the implementation in src/; \
                     state the contract over the other parameters and the result, or declare \
                     a spec fn that reads what you need",
                ));
            }
            todo.extend(e.children());
        }
    }
    out
}

/// Parse and check one spec file's text on its own, as [`SpecSet::load`]
/// does for each file on disk, but with spans starting at 0 (so errors
/// point into `source`): for an editor buffer. `rel` is the file's path
/// relative to the project root (`specs/net/port.fcs`), which names its
/// spec module.
pub fn check_source(source: &str, rel: &str) -> Result<SpecFile, CompileError> {
    let module = module_of(rel).map_err(|why| {
        CompileError::parse_with_hint(
            format!("bad spec file name {}: {}", rel, why),
            0..0,
            source,
            "spec file names are identifiers: `specs/net/port.fcs` is the spec module \
             `net::port`",
        )
    })?;
    let sf = SpecFile {
        path: rel.to_string(),
        module,
        file: parse(source, rel)?,
        text: source.to_string(),
    };
    let errors = validate_file(&sf);
    if errors.is_empty() {
        Ok(sf)
    } else {
        Err(CompileError::multiple(errors))
    }
}

const TYPE_HINT: &str = "a spec can only name primitive types (i32, u8, bool, ...), pointers, \
                         slices and arrays of them, the prelude's `Vec[T]` and `Str` (since \
                         1.6), and the types declared in its own spec file: specs cannot \
                         depend on src/";

/// How an opaque type `type Store;` of a spec file appears in an expanded
/// signature (RFC 0017): a name no source type can spell (it has a space).
const OPAQUE_PREFIX: &str = "opaque ";

fn opaque(name: &str) -> TypeExpr {
    TypeExpr::Named(format!("{}{}", OPAQUE_PREFIX, name))
}

/// The opaque type `ty` stands for, if it is one: `Store`.
fn opaque_name(ty: &TypeExpr) -> Option<&str> {
    match ty {
        TypeExpr::Named(n) => n.strip_prefix(OPAQUE_PREFIX),
        _ => None,
    }
}

/// Does `ty` mention an opaque type anywhere?
fn mentions_opaque(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Named(_) => opaque_name(ty).is_some(),
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Rawm(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Untrusted(t)
        | TypeExpr::Arr(t, _) => mentions_opaque(t),
        TypeExpr::Res(a, b) => mentions_opaque(a) || mentions_opaque(b),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(mentions_opaque),
        TypeExpr::Fn { params, ret, .. } => {
            params.iter().any(mentions_opaque) || mentions_opaque(ret)
        }
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
    }
}

/// Does the implementation's type `have` match the spec's `want`? Equal as
/// written, except that an opaque type of the spec (RFC 0017) matches any
/// named type, which is recorded in `found` as `(opaque, named)`.
fn match_type(have: &TypeExpr, want: &TypeExpr, found: &mut Vec<(String, String)>) -> bool {
    if !mentions_opaque(want) {
        return crate::fmt::type_to_source(have) == crate::fmt::type_to_source(want);
    }
    if let Some(o) = opaque_name(want) {
        return match have {
            TypeExpr::Named(n) => {
                found.push((o.to_string(), n.clone()));
                true
            }
            _ => false,
        };
    }
    match (have, want) {
        (TypeExpr::Ref(a), TypeExpr::Ref(b))
        | (TypeExpr::Mref(a), TypeExpr::Mref(b))
        | (TypeExpr::Raw(a), TypeExpr::Raw(b))
        | (TypeExpr::Rawm(a), TypeExpr::Rawm(b))
        | (TypeExpr::Own(a), TypeExpr::Own(b))
        | (TypeExpr::Slice(a), TypeExpr::Slice(b))
        | (TypeExpr::Opt(a), TypeExpr::Opt(b)) => match_type(a, b, found),
        (TypeExpr::Arr(a, n), TypeExpr::Arr(b, m)) => n == m && match_type(a, b, found),
        (TypeExpr::Res(a, b), TypeExpr::Res(c, d)) => {
            match_type(a, c, found) && match_type(b, d, found)
        }
        (TypeExpr::NamedGeneric(n, xs), TypeExpr::NamedGeneric(m, ys)) => {
            n == m
                && xs.len() == ys.len()
                && xs.iter().zip(ys).all(|(x, y)| match_type(x, y, found))
        }
        _ => false,
    }
}

/// A spec type for a message: an opaque type by its name.
fn show_type(ty: &TypeExpr) -> String {
    crate::fmt::type_to_source(ty).replace(OPAQUE_PREFIX, "")
}

/// The prelude's text type, which a spec may name (RFC 0017).
const STR: &str = "Str";

/// The prelude's vector type, which a spec may name (RFC 0017).
const VEC: &str = "Vec";

/// `<root>/specs/**/*.fcs`, sorted.
pub fn spec_paths(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some(SPEC_EXT) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join(SPEC_DIR), &mut out);
    out.sort();
    out
}

/// `path` relative to `root`, with `/` separators.
pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The spec module of `specs/a/b.fcs`: `["a", "b"]`.
fn module_of(rel: &str) -> Result<Vec<String>, String> {
    let inner = rel
        .strip_prefix(&format!("{}/", SPEC_DIR))
        .unwrap_or(rel)
        .strip_suffix(&format!(".{}", SPEC_EXT))
        .unwrap_or(rel);
    let parts: Vec<String> = inner.split('/').map(str::to_string).collect();
    for p in &parts {
        let ok = p
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            return Err(format!("`{}` is not an identifier", p));
        }
    }
    Ok(parts)
}

/// The spec file's aliases by name.
fn alias_map(sf: &SpecFile) -> BTreeMap<String, &TypeAliasDecl> {
    sf.aliases().map(|a| (a.name.clone(), a)).collect()
}

/// `ty` with every spec alias replaced by its base type. A refined alias
/// is only allowed at the top (`top`), where its predicate can become a
/// contract clause; `chain` collects the predicates met on the way down,
/// outermost alias first.
fn expand_type(
    ty: &TypeExpr,
    aliases: &BTreeMap<String, &TypeAliasDecl>,
    chain: &mut Vec<Expr>,
    top: bool,
) -> Result<TypeExpr, String> {
    expand_type_at(ty, aliases, chain, top, 0)
}

fn expand_type_at(
    ty: &TypeExpr,
    aliases: &BTreeMap<String, &TypeAliasDecl>,
    chain: &mut Vec<Expr>,
    top: bool,
    depth: usize,
) -> Result<TypeExpr, String> {
    let inner = |t: &TypeExpr| expand_type_at(t, aliases, &mut Vec::new(), false, depth + 1);
    let boxed = |t: &TypeExpr| inner(t).map(Box::new);
    Ok(match ty {
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => ty.clone(),
        // The prelude's `Str` (RFC 0017, since 1.6): a spec can describe
        // functions over runtime text. A spec alias of that name wins.
        TypeExpr::Named(name) if name == STR && !aliases.contains_key(name) => ty.clone(),
        TypeExpr::Named(name) => {
            let Some(alias) = aliases.get(name) else {
                return Err(format!(
                    "`{}` is not a type declared in this spec file",
                    name
                ));
            };
            if depth > aliases.len() {
                return Err(format!("the type `{}` refers to itself", name));
            }
            // An opaque type (RFC 0017): bound to a struct by each
            // implementation ([`Binder`]), never looked inside.
            if alias.is_opaque() {
                if !chain.is_empty() {
                    return Err(format!(
                        "the refined type `{}` names the opaque type `{}`; a refinement \
                         needs a type a predicate can read",
                        name, alias.name
                    ));
                }
                return Ok(opaque(&alias.name));
            }
            if let Some(pred) = &alias.refinement {
                if !top {
                    return Err(format!(
                        "the refined type `{}` can only be a whole parameter or return type \
                         in a spec",
                        name
                    ));
                }
                chain.push(pred.clone());
            }
            expand_type_at(&alias.ty, aliases, chain, top, depth + 1)?
        }
        // The prelude's `Vec[T]` of a type a spec may name (RFC 0017).
        TypeExpr::NamedGeneric(name, args) if name == VEC && args.len() == 1 => {
            TypeExpr::NamedGeneric(name.clone(), vec![inner(&args[0])?])
        }
        TypeExpr::NamedGeneric(name, _) => {
            return Err(format!(
                "`{}[...]` is not a type declared in this spec file",
                name
            ));
        }
        TypeExpr::Ref(t) => TypeExpr::Ref(boxed(t)?),
        TypeExpr::Mref(t) => TypeExpr::Mref(boxed(t)?),
        TypeExpr::Raw(t) => TypeExpr::Raw(boxed(t)?),
        TypeExpr::Rawm(t) => TypeExpr::Rawm(boxed(t)?),
        TypeExpr::Own(t) => TypeExpr::Own(boxed(t)?),
        TypeExpr::Slice(t) => TypeExpr::Slice(boxed(t)?),
        TypeExpr::Opt(t) => TypeExpr::Opt(boxed(t)?),
        TypeExpr::Untrusted(t) => TypeExpr::Untrusted(boxed(t)?),
        TypeExpr::Arr(t, n) => TypeExpr::Arr(boxed(t)?, n.clone()),
        TypeExpr::Res(t, e) => TypeExpr::Res(boxed(t)?, boxed(e)?),
        TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => TypeExpr::Fn {
            is_unsafe: *is_unsafe,
            params: params.iter().map(inner).collect::<Result<_, _>>()?,
            ret: boxed(ret)?,
        },
    })
}

/// A spec with its aliases expanded: base types, and the refinements of
/// its parameter and return types turned into contract clauses.
#[derive(Debug, Clone)]
pub struct Expanded {
    pub params: Vec<Param>,
    pub return_type: TypeExpr,
    /// Parameter refinements, then the spec's `@requires`.
    pub requires: Vec<Expr>,
    /// The spec's `@ensures`, then the return type's refinement.
    pub ensures: Vec<Expr>,
    pub verify: Option<crate::verify::VerifyLevel>,
    /// The spec's `@example`s (#180): every implementation inherits them.
    pub examples: Vec<Expr>,
    /// The spec says `@panics(never)` (#179): every implementation must
    /// prove it never traps.
    pub panics_never: bool,
    /// The spec says `@validator` (RFC 0025): every implementation is a
    /// validator, and the spec's `@ensures` is what valid means.
    pub validator: bool,
}

/// Expand `f`, a `spec fn` of `sf`.
pub fn expand(sf: &SpecFile, f: &FnDecl) -> Result<Expanded, String> {
    let aliases = alias_map(sf);
    let mut params = Vec::new();
    let mut requires = Vec::new();
    let mut seen = BTreeSet::new();
    for p in &f.params {
        if !seen.insert(p.name.as_str()) {
            return Err(format!("parameter `{}` is declared twice", p.name));
        }
        let mut chain = Vec::new();
        let ty = expand_type(&p.ty, &aliases, &mut chain, true)
            .map_err(|why| format!("parameter `{}`: {}", p.name, why))?;
        let value = Expr::Ident {
            name: p.name.clone(),
            span: p.span.clone(),
        };
        requires.extend(
            chain
                .iter()
                .map(|pred| crate::refine::substitute_self(pred, &value)),
        );
        params.push(Param {
            name: p.name.clone(),
            ty,
            span: p.span.clone(),
        });
    }
    requires.extend(f.requires.iter().cloned());
    let mut chain = Vec::new();
    let return_type = expand_type(&f.return_type, &aliases, &mut chain, true)
        .map_err(|why| format!("return type: {}", why))?;
    let mut ensures: Vec<Expr> = f.ensures.clone();
    let result = Expr::Ident {
        name: "result".to_string(),
        span: f.span.clone(),
    };
    ensures.extend(
        chain
            .iter()
            .map(|pred| crate::refine::substitute_self(pred, &result)),
    );
    Ok(Expanded {
        params,
        return_type,
        requires,
        ensures,
        verify: f.verify,
        examples: f.examples.clone(),
        panics_never: matches!(f.panics, Some(crate::ast::PanicsAnnot::Never)),
        validator: crate::untrusted::is_validator(f),
    })
}

/// One function bound to a spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// The implementing function, `f` or `m::f`.
    pub function: String,
    /// The spec, `module::name`.
    pub spec: String,
    /// The spec file, `specs/module.fcs`.
    pub spec_file: String,
}

impl Binding {
    /// `{"function", "spec", "spec_file"}`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "function": self.function,
            "spec": self.spec,
            "spec_file": self.spec_file,
        })
    }
}

/// The bindings as a JSON array.
pub fn bindings_json(bindings: &[Binding]) -> serde_json::Value {
    serde_json::Value::Array(bindings.iter().map(Binding::to_json).collect())
}

/// Bind every `@implements` in `ast` to its spec in `specs`: check the
/// signature, then add the spec's contracts to the function's. `source`
/// is the entry file's text (for diagnostics; spans in module files are
/// relocated by the caller). `specs_dir` names the directory searched,
/// for the "unknown spec" message.
pub fn bind(
    ast: &mut File,
    specs: &SpecSet,
    source: &str,
    specs_dir: Option<&Path>,
) -> Result<Vec<Binding>, CompileError> {
    let mut b = Binder {
        specs,
        source,
        specs_dir,
        bindings: Vec::new(),
        errors: Vec::new(),
        opaque: BTreeMap::new(),
    };
    b.items(&mut ast.items, &mut Vec::new());
    if b.errors.is_empty() {
        b.bindings.sort_by(|x, y| x.function.cmp(&y.function));
        Ok(b.bindings)
    } else {
        Err(CompileError::multiple(b.errors))
    }
}

struct Binder<'a> {
    specs: &'a SpecSet,
    source: &'a str,
    specs_dir: Option<&'a Path>,
    bindings: Vec<Binding>,
    errors: Vec<CompileError>,
    /// Each opaque type (`spec_module::Store`, RFC 0017) and the type of
    /// src/ it was first bound to, with the implementation that did.
    opaque: BTreeMap<String, (String, String)>,
}

impl Binder<'_> {
    fn items(&mut self, items: &mut [Item], path: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Fn(f) if f.implements.is_some() => {
                    let mut name = path.clone();
                    name.push(f.name.clone());
                    if let Err(e) = self.bind_fn(f, &name.join("::")) {
                        self.errors.push(e);
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &mut m.body {
                        path.push(m.name.clone());
                        self.items(body, path);
                        path.pop();
                    }
                }
                Item::Impl(block) => {
                    for m in &block.methods {
                        if let Some(i) = &m.implements {
                            self.errors.push(CompileError::resolve_with_hint(
                                "'@implements' is only allowed on free functions",
                                i.span.clone(),
                                self.source,
                                "move the implementation to a free function and call it \
                                 from the method",
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn bind_fn(&mut self, f: &mut FnDecl, display: &str) -> Result<(), CompileError> {
        let Some(imp) = f.implements.clone() else {
            return Ok(());
        };
        let src = self.source;
        let Some((sf, spec)) = self.specs.find(&imp.path) else {
            let known: Vec<String> = self.specs.specs().into_iter().map(|s| s.0).collect();
            let hint = if self.specs.is_empty() {
                match self.specs_dir {
                    Some(dir) => format!(
                        "no spec files found in {}: a spec `math::clamp` is `spec fn clamp` \
                         in specs/math.fcs",
                        dir.display()
                    ),
                    None => "spec files live in the specs/ directory of a project \
                             (next to fastc.toml); this file is not in a project"
                        .to_string(),
                }
            } else {
                format!("known specs: {}", known.join(", "))
            };
            return Err(CompileError::resolve_with_hint(
                format!("unknown spec `{}`", imp.display()),
                imp.span.clone(),
                src,
                hint,
            ));
        };
        let spec_name = sf.qualify(&spec.name);
        // `validate` already accepted it.
        let exp = expand(sf, spec).map_err(|why| {
            CompileError::resolve(
                format!("in spec `{}`: {}", spec_name, why),
                imp.span.clone(),
                src,
            )
        })?;

        let mut found: Vec<(String, String)> = Vec::new();
        let mismatch = |what: String| {
            CompileError::type_error_with_hint(
                format!(
                    "`{}` does not match the signature of spec `{}`: {}",
                    display, spec_name, what
                ),
                imp.span.clone(),
                src,
                format!(
                    "the spec in {} is `{}`; an implementation takes the same parameters \
                     (names and types, with the spec's types written as their base types) \
                     and returns the same type",
                    sf.path,
                    spec_signature(spec_name.as_str(), &exp).replace(OPAQUE_PREFIX, "")
                ),
            )
        };
        if !f.generics.is_empty() {
            return Err(mismatch("it is generic".to_string()));
        }
        if f.params.len() != exp.params.len() {
            return Err(mismatch(format!(
                "it takes {} parameter{}, the spec {}",
                f.params.len(),
                if f.params.len() == 1 { "" } else { "s" },
                exp.params.len()
            )));
        }
        for (i, (p, q)) in f.params.iter().zip(&exp.params).enumerate() {
            if p.name != q.name {
                return Err(mismatch(format!(
                    "parameter {} is `{}`, the spec calls it `{}`",
                    i + 1,
                    p.name,
                    q.name
                )));
            }
            if !match_type(&p.ty, &q.ty, &mut found) {
                return Err(mismatch(format!(
                    "parameter `{}` has type `{}`, the spec `{}`",
                    p.name,
                    crate::fmt::type_to_source(&p.ty),
                    show_type(&q.ty)
                )));
            }
        }
        if !match_type(&f.return_type, &exp.return_type, &mut found) {
            return Err(mismatch(format!(
                "it returns `{}`, the spec `{}`",
                crate::fmt::type_to_source(&f.return_type),
                show_type(&exp.return_type)
            )));
        }
        // Each opaque type of the spec file names one type of src/, the
        // same for every implementation (RFC 0017).
        let module: Vec<&str> = display
            .rsplit_once("::")
            .map_or(Vec::new(), |(m, _)| m.split("::").collect());
        for (opaque, ty) in found {
            let key = format!("{}::{}", sf.module_name(), opaque);
            let ty = if ty.contains("::") || module.is_empty() {
                ty
            } else {
                format!("{}::{}", module.join("::"), ty)
            };
            match self.opaque.get(&key) {
                Some((bound, by)) if *bound != ty => {
                    return Err(CompileError::type_error_with_hint(
                        format!(
                            "`{}` binds the opaque type `{}` to `{}`, but `{}` binds it to `{}`",
                            display, key, ty, by, bound
                        ),
                        imp.span.clone(),
                        src,
                        "an opaque type of a spec file stands for one type of src/: use the \
                         same struct in every implementation",
                    ));
                }
                Some(_) => {}
                None => {
                    self.opaque.insert(key, (ty, display.to_string()));
                }
            }
        }

        // The implementation's own @requires must already follow from the
        // spec's: otherwise it rejects inputs the spec promises to accept.
        let text = |e: &Expr| crate::fmt::expr_to_source(e);
        let spec_req: BTreeSet<String> = exp.requires.iter().map(text).collect();
        for (i, r) in f.requires.iter().enumerate() {
            if spec_req.contains(&text(r)) {
                continue;
            }
            if let Err(why) = implied_by_spec(f, &exp, i) {
                return Err(CompileError::verification(
                    format!(
                        "`{}` strengthens the precondition of spec `{}`: `@requires({})` {}",
                        display,
                        spec_name,
                        text(r),
                        why
                    ),
                    r.span(),
                    src,
                    format!(
                        "an implementation must accept every input its spec accepts. Remove \
                         this @requires, or ask the spec's owner to change the spec in {} \
                         (the spec's @requires are added to this function automatically)",
                        sf.path
                    ),
                ));
            }
        }

        let (requires, ensures) = merge_clauses(&exp, &f.requires, &f.ensures);
        f.requires = requires;
        f.ensures = ensures;
        // The spec's examples (#180) hold for every implementation; its
        // `@panics(never)` (#179) is a promise each one must keep.
        let mut examples = exp.examples.clone();
        for e in &f.examples {
            if !examples.iter().any(|x| text(x) == text(e)) {
                examples.push(e.clone());
            }
        }
        f.examples = examples;
        if exp.panics_never {
            match &f.panics {
                None | Some(crate::ast::PanicsAnnot::Never) => {
                    f.panics = Some(crate::ast::PanicsAnnot::Never);
                }
                Some(_) => {
                    return Err(CompileError::verification(
                        format!(
                            "`{}` weakens spec `{}`: the spec says @panics(never)",
                            display, spec_name
                        ),
                        imp.span.clone(),
                        src,
                        "drop this function's own @panics annotation: it inherits \
                         @panics(never) from the spec",
                    ));
                }
            }
        }
        if let Some(level) = exp.verify {
            f.verify = Some(f.verify.map_or(level, |v| v.max(level)));
        }
        if exp.validator && !crate::untrusted::is_validator(f) {
            f.annotations.push(crate::untrusted::VALIDATOR.to_string());
        }
        self.bindings.push(Binding {
            function: display.to_string(),
            spec: spec_name,
            spec_file: sf.path.clone(),
        });
        Ok(())
    }
}

/// The contract of a function bound to the spec `exp`, given its own
/// `requires` and `ensures`: the spec's clauses first, then the
/// implementation's own, without repeating a clause (by canonical
/// text). So the first `exp.requires.len()` requires and the first
/// `exp.ensures.len()` ensures are the spec's, and obligation indices
/// follow this order.
pub fn merge_clauses(
    exp: &Expanded,
    requires: &[Expr],
    ensures: &[Expr],
) -> (Vec<Expr>, Vec<Expr>) {
    fn merge(spec: &[Expr], own: &[Expr]) -> Vec<Expr> {
        let text = |e: &Expr| crate::fmt::expr_to_source(e);
        let mut out = spec.to_vec();
        let mut have: BTreeSet<String> = spec.iter().map(text).collect();
        for c in own {
            if have.insert(text(c)) {
                out.push(c.clone());
            }
        }
        out
    }
    (merge(&exp.requires, requires), merge(&exp.ensures, ensures))
}

/// Does the spec's precondition imply the implementation's `@requires`
/// number `i`? `Ok` when Z3 proves it; otherwise why not.
fn implied_by_spec(f: &FnDecl, exp: &Expanded, i: usize) -> Result<(), String> {
    // The implementation's signature (the spec's, checked above) with the
    // spec's @requires followed by the clause, as a standalone function the
    // typechecker can type: VIR needs the types to encode the clauses.
    const PROBE: &str = "spec_probe";
    let mut probe = f.clone();
    let own = probe.requires[i].clone();
    probe.name = PROBE.to_string();
    probe.implements = None;
    probe.verify = None;
    probe.doc_comments.clear();
    probe.annotations.clear();
    probe.mem = None;
    probe.panics = None;
    probe.purity = None;
    probe.complexity = None;
    probe.is_test = false;
    probe.body = crate::ast::Block {
        stmts: Vec::new(),
        span: f.body.span.clone(),
    };
    probe.requires = exp.requires.clone();
    probe.requires.push(own);
    probe.ensures = Vec::new();
    let (file, types) = crate::specgate::typed(
        &File {
            items: vec![Item::Fn(probe)],
        },
        true,
    );
    let Some(Item::Fn(probe)) = file.items.first() else {
        return Err("could not be checked".to_string());
    };
    let vir = crate::vir::lower::lower_function(
        probe,
        PROBE,
        types.as_ref().and_then(|t| t.function(PROBE)),
    );
    let vars: Vec<(String, crate::vir::Var)> = vir
        .params
        .iter()
        .map(|p| (p.source.clone(), p.var.clone()))
        .collect();
    let n = exp.requires.len();
    let mut hyps = Vec::with_capacity(n);
    for h in &vir.requires[..n] {
        match h {
            Ok(h) => hyps.push(h.clone()),
            Err(why) => return Err(format!("could not be checked ({})", why)),
        }
    }
    let goal = match &vir.requires[n] {
        Ok(g) => g.clone(),
        Err(why) => return Err(format!("could not be checked ({})", why)),
    };
    match crate::discharge::check_implication(&vars, &hyps, &goal, 2000) {
        crate::discharge::Implication::Holds => Ok(()),
        crate::discharge::Implication::Fails { model } => {
            let cx: Vec<String> = model
                .iter()
                .map(|(k, v)| format!("{} = {}", k, v))
                .collect();
            Err(format!(
                "rejects an input the spec accepts ({})",
                cx.join(", ")
            ))
        }
        crate::discharge::Implication::Unknown(why) => Err(format!(
            "is not one of the spec's @requires, and could not be shown to follow from \
             them ({})",
            why
        )),
    }
}

/// `spec fn name(x: i32) -> i32`, for messages.
fn spec_signature(name: &str, exp: &Expanded) -> String {
    let params: Vec<String> = exp
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, crate::fmt::type_to_source(&p.ty)))
        .collect();
    format!(
        "fn {}({}) -> {}",
        name.rsplit("::").next().unwrap_or(name),
        params.join(", "),
        crate::fmt::type_to_source(&exp.return_type)
    )
}

/// Does `ast` use `@implements` anywhere?
pub fn uses_implements(ast: &File) -> bool {
    fn walk(items: &[Item]) -> bool {
        items.iter().any(|i| match i {
            Item::Fn(f) => f.implements.is_some(),
            Item::Mod(m) => m.body.as_deref().is_some_and(walk),
            Item::Impl(b) => b.methods.iter().any(|m| m.implements.is_some()),
            _ => false,
        })
    }
    walk(&ast.items)
}

/// Canonical source of a spec item, without comments, doc comments or
/// layout: what the approval lock hashes and records.
pub fn canonical(item: &Item) -> String {
    let mut f = crate::fmt::Formatter::new();
    f.set_spec_mode(true);
    f.format_file(&File {
        items: vec![strip_docs(item)],
    });
    let mut out = f.finish();
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn strip_docs(item: &Item) -> Item {
    match item {
        Item::Fn(f) => {
            let mut f = f.clone();
            f.doc_comments.clear();
            Item::Fn(f)
        }
        Item::TypeAlias(a) => {
            let mut a = a.clone();
            a.doc_comments.clear();
            Item::TypeAlias(a)
        }
        other => other.clone(),
    }
}

/// One spec in `fastc spec list`.
#[derive(Debug, Clone)]
pub struct ListedSpec {
    /// `module::name`.
    pub name: String,
    pub file: String,
    /// Doc comment lines.
    pub doc: Vec<String>,
    /// Canonical source.
    pub source: String,
    /// The functions implementing it.
    pub implementations: Vec<String>,
}

/// `fastc spec list`: every spec, its contract and its implementations.
#[derive(Debug, Clone, Default)]
pub struct SpecList {
    pub specs: Vec<ListedSpec>,
    /// Type aliases, as (name, file, canonical source).
    pub types: Vec<(String, String, String)>,
}

/// List `specs` with the functions `bindings` bind to them.
pub fn list(specs: &SpecSet, bindings: &[Binding]) -> SpecList {
    let mut out = SpecList::default();
    for (name, sf, f) in specs.specs() {
        out.specs.push(ListedSpec {
            implementations: bindings
                .iter()
                .filter(|b| b.spec == name)
                .map(|b| b.function.clone())
                .collect(),
            name,
            file: sf.path.clone(),
            doc: f.doc_comments.clone(),
            source: canonical(&Item::Fn(f.clone())),
        });
    }
    for sf in &specs.files {
        for a in sf.aliases() {
            out.types.push((
                sf.qualify(&a.name),
                sf.path.clone(),
                canonical(&Item::TypeAlias(a.clone())),
            ));
        }
    }
    out.types.sort();
    out
}

impl SpecList {
    /// JSON, schema `fastc.spec_list.v1`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": "fastc.spec_list.v1",
            "specs": self.specs.iter().map(|s| serde_json::json!({
                "name": s.name,
                "file": s.file,
                "doc": s.doc,
                "source": s.source,
                "implementations": s.implementations,
            })).collect::<Vec<_>>(),
            "types": self.types.iter().map(|(n, f, src)| serde_json::json!({
                "name": n, "file": f, "source": src,
            })).collect::<Vec<_>>(),
        })
    }

    /// Markdown.
    pub fn to_markdown(&self) -> String {
        let mut s = String::from("# Specs\n\n");
        if self.specs.is_empty() && self.types.is_empty() {
            s.push_str("No spec files in specs/.\n");
            return s;
        }
        for spec in &self.specs {
            s.push_str(&format!("## `{}` ({})\n\n", spec.name, spec.file));
            for line in &spec.doc {
                s.push_str(line);
                s.push('\n');
            }
            if !spec.doc.is_empty() {
                s.push('\n');
            }
            s.push_str("```\n");
            s.push_str(&spec.source);
            s.push_str("```\n\n");
            if spec.implementations.is_empty() {
                s.push_str("Implemented by: nothing yet.\n\n");
            } else {
                let names: Vec<String> = spec
                    .implementations
                    .iter()
                    .map(|f| format!("`{}`", f))
                    .collect();
                s.push_str(&format!("Implemented by: {}.\n\n", names.join(", ")));
            }
        }
        if !self.types.is_empty() {
            s.push_str("## Types\n\n");
            for (name, file, src) in &self.types {
                s.push_str(&format!("- `{}` ({}): `{}`\n", name, file, src.trim_end()));
            }
        }
        s
    }
}
