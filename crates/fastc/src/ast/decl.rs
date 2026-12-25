//! Declaration AST nodes

use super::{Block, ConstExpr, Span, TypeExpr};

/// `@mem(arena = <ident>)` — names the memory region this function
/// allocates from. v1.x is documentation-only; arena-aware allocators
/// land in v2.x. Stored verbatim so `fastc explain` can echo it and
/// downstream tools can consume it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemAnnot {
    pub arena: String,
}

/// `@panics(never | no_explicit | always | on = <expr>)` — declares the
/// function's panic surface.
///
/// - `Never` (since 1.5, #179): no execution that starts in a state
///   satisfying the function's `@requires` can trap. Every trap site it
///   can reach (its safety checks, contract checks, call-site
///   preconditions, and its callees) must be proven unreachable; see
///   `crate::panics`.
/// - `NoExplicit`: the pre-1.5 meaning of `Never`. The function does not
///   reach an explicit trap (`panic`, `abort`, `exit`, `fc_trap`) through
///   its call graph; implicit traps (overflow, bounds) are not tracked.
/// - `Always` is documentation. `On(cond)` declares the panic happens
///   iff `cond` holds (documentation in v1.x).
#[derive(Debug, Clone)]
pub enum PanicsAnnot {
    Never,
    NoExplicit,
    Always,
    On(super::Expr),
}

/// `@purity(pure | effect | io)` — observable-effect classification.
/// `Pure` ⇒ no allocation, no global mutation, no I/O. `Effect` ⇒ may
/// mutate parameters or globals but no I/O. `Io` ⇒ consumes a cap
/// token; observable outside the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PurityLevel {
    Pure,
    Effect,
    Io,
}

/// `@complexity(O(<expr>))` — informational time-complexity bound.
/// v1.x is documentation-only; the expression is parsed into a small
/// DSL (Const / N / Log / Mul / Add / Pow) so downstream tools can
/// reason about it without re-parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BigO {
    /// `O(1)` — constant time
    Const,
    /// `O(n)` — linear in the size variable
    N,
    /// `O(log n)`
    Log,
    /// `O(n log n)`
    NLogN,
    /// `O(n^k)` for k ≥ 2
    NPow(u32),
    /// `O(2^n)` — exponential
    Exp,
    /// Fallback: opaque big-O string for shapes we don't classify
    Other(String),
}

/// A top-level item
// FnDecl dominates the size; boxing it would touch every pass for no
// measurable gain on file-sized ASTs.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Const(ConstDecl),
    Opaque(OpaqueDecl),
    Extern(ExternBlock),
    Use(UseDecl),
    Mod(ModDecl),
    /// `impl Type { ... }` (inherent) or `impl Trait for Type { ... }`
    /// (trait impl). Stage 1.0 slice 1 and slice 2 respectively. Methods
    /// are desugared to free functions named `Type_method` between parse
    /// and resolve so the rest of the pipeline sees only ordinary call
    /// sites.
    Impl(ImplBlock),
    /// `trait Foo { fn method(self: ref(Self), ...) -> T; ... }`. Stage
    /// 1.0 slice 2.
    Trait(TraitDecl),
    /// `type Name = Type;` or `type Name = Type where pred;` (#22).
    TypeAlias(TypeAliasDecl),
}

/// A type alias, optionally refined by a predicate over `self`:
/// `type Port = u16 where self > 0;`.
///
/// Aliases are transparent: after `crate::refine::prepare` every use is
/// replaced by the base type. A refined alias additionally makes every
/// flow of a value into it an obligation (see `crate::refine`).
#[derive(Debug, Clone)]
pub struct TypeAliasDecl {
    pub name: String,
    /// The aliased type, as written (another alias is allowed).
    /// [`TypeExpr::Infer`] for an opaque type of a spec file, `type
    /// Store;` (RFC 0017): see [`TypeAliasDecl::is_opaque`].
    pub ty: TypeExpr,
    /// The `where` predicate, over `self` and constants.
    pub refinement: Option<super::Expr>,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

impl TypeAliasDecl {
    /// An opaque type of a spec file (RFC 0017, since 1.6): `type Store;`
    /// names a type an implementation defines in `src/`, which the spec
    /// can pass around but not look inside.
    pub fn is_opaque(&self) -> bool {
        matches!(self.ty, TypeExpr::Infer) && self.refinement.is_none()
    }
}

/// An inherent or trait impl block.
///
/// * Inherent: `impl Type { ... }` — `trait_name` is `None`.
/// * Trait:    `impl Trait for Type { ... }` — `trait_name` is `Some("Trait")`.
#[derive(Debug, Clone)]
pub struct ImplBlock {
    /// Name of the type these methods are attached to.
    pub target: String,
    /// Name of the trait being implemented (`None` for an inherent impl).
    pub trait_name: Option<String>,
    /// Methods declared inside the block. Each method's body may reference
    /// `Self` (the type) and `self` (the receiver parameter).
    pub methods: Vec<FnDecl>,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

/// `trait Foo { fn method(self: ref(Self), ...) -> T; ... }`.
///
/// A trait declares a set of method prototypes (no bodies). Types
/// implement the trait via `impl Foo for Bar { ... }`, which is parsed as
/// an `ImplBlock` with `trait_name: Some("Foo")`.
#[derive(Debug, Clone)]
pub struct TraitDecl {
    pub name: String,
    /// Method prototypes — same shape as `FnProto` but stored inline so the
    /// signature includes `self` and may use `Self`.
    pub methods: Vec<FnProto>,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

/// Function declaration
#[derive(Debug, Clone)]
pub struct FnDecl {
    /// Declared `pub fn`. A function without `pub` inside a module is
    /// private to that module (and the modules nested in it).
    /// Functions the compiler synthesizes (impl methods, lifted
    /// closures) are public.
    pub is_pub: bool,
    pub is_unsafe: bool,
    pub name: String,
    /// Type parameters declared with `fn name[T, U](...)`. Empty for
    /// non-generic functions.
    pub generics: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: TypeExpr,
    pub body: Block,
    pub span: Span,
    /// Doc comment lines (`///`) preceding this declaration, stripped of
    /// the `///` prefix and a single optional leading space.
    pub doc_comments: Vec<String>,
    /// `@noalloc`, `@nodiverg`, `@pure` and future attribute names
    /// attached to this function. Stored as plain strings so adding
    /// a new attribute keyword in the lexer doesn't require touching
    /// every AST walker.
    pub annotations: Vec<String>,
    /// `@requires(expr)` runtime preconditions. Each entry is the
    /// boolean expression the caller must satisfy. Lowered to
    /// `if (!cond) fc_trap();` at the function-body prologue. SMT
    /// discharge replaces the runtime trap in stage 2.1.
    pub requires: Vec<super::Expr>,
    /// `@ensures(expr)` runtime postconditions. Each entry is a
    /// boolean expression that must hold at every function exit.
    /// Inside the expression, the identifier `result` refers to
    /// the value the function is about to return. Lowered by
    /// capturing every `return EXPR;` into a temp `__ensures_result`
    /// and inserting `if (!cond) fc_trap();` immediately before
    /// the return. v2.1 will hand these to the SMT discharge
    /// pipeline alongside `@requires`.
    pub ensures: Vec<super::Expr>,
    /// `@mem(arena = ident)` — optional memory-region declaration.
    /// Documentation-only in v1.x; surfaced through `fastc explain`.
    pub mem: Option<MemAnnot>,
    /// `@panics(never | always | on = expr)` — optional panic-surface
    /// declaration. `Never` is enforced by the annotation-check pass;
    /// the other variants are documentation-only in v1.x.
    pub panics: Option<PanicsAnnot>,
    /// `@purity(pure | effect | io)` — optional effect classification.
    /// `Pure` is enforced (no alloc, no global mutation, no I/O).
    pub purity: Option<PurityLevel>,
    /// `@complexity(O(<expr>))` — informational complexity bound.
    /// Documentation-only in v1.x; surfaced through `fastc explain`.
    pub complexity: Option<BigO>,
    /// `@test` — function is a unit test, only emitted under `--test`.
    /// B3 inline `test { }` blocks set this implicitly on every fn
    /// inside the block; users can also annotate free functions.
    pub is_test: bool,
    /// The name of a `test "name" { ... }` block (since 1.5, #190). The
    /// parser turns such a block into a test function named
    /// [`TEST_BLOCK_PREFIX`]`N` with this display name. `None` for every
    /// other function, `@test` ones included.
    pub test_name: Option<String>,
    /// Half-open bounds in parameter order for exhaustive test blocks.
    pub test_domains: Vec<std::ops::Range<i32>>,
    /// `@verify(V0..V3)` — raises this function's verification level
    /// above the build's. `None` means "use the build level".
    pub verify: Option<crate::verify::VerifyLevel>,
    /// `@implements(path::name)`: this function implements the `spec fn`
    /// `name` of the spec file `specs/path.fcs` (#24). The binding pass
    /// (`crate::specfile::bind`) checks the signature and adds the spec's
    /// contracts to this function's own.
    pub implements: Option<ImplementsAnnot>,
    /// `@example(f(args) == value)` clauses (#180), as written: concrete
    /// input/output pairs the contract must entail. Checked by
    /// `crate::examples`; they never reach the C output.
    pub examples: Vec<super::Expr>,
    /// `@decreases(e, ...)` (#294, RFC 0018): the termination measure of a
    /// recursive function, over its parameters on entry. Every call to a
    /// function of the same call-graph cycle must make it strictly
    /// smaller. Proof-only. (`@terminates` is the string `terminates` in
    /// [`FnDecl::annotations`].)
    pub decreases: Option<super::Decreases>,
}

/// The [`FnDecl::annotations`] entry of `@export_checked` (RFC 0024): every
/// `@requires` keeps its entry check at every level, V0 included, and no
/// call-site proof removes it, because a host language can call the
/// function with any arguments.
pub const EXPORT_CHECKED: &str = "export_checked";

/// The [`FnDecl::annotations`] entry of `@overflow(wrap)` (RFC 0033):
/// unsigned `+ - *` (and unary `-`) in the function's body and contract
/// clauses wrap modulo 2^N instead of trapping, and carry no obligation.
/// Signed arithmetic is unaffected.
pub const OVERFLOW_WRAP: &str = "overflow(wrap)";

impl FnDecl {
    /// Declared `@export_checked` (RFC 0024).
    pub fn is_export_checked(&self) -> bool {
        self.annotations.iter().any(|a| a == EXPORT_CHECKED)
    }

    /// Declared `@overflow(wrap)` (RFC 0033): its unsigned arithmetic
    /// wraps.
    pub fn wraps_unsigned(&self) -> bool {
        self.annotations.iter().any(|a| a == OVERFLOW_WRAP)
    }
}

/// The function-name prefix of a `test "name" { ... }` block (#190).
pub const TEST_BLOCK_PREFIX: &str = "__fc_test_";

/// The annotation that marks a named predicate, `pred name(args) = e;`
/// (RFC 0023). The parser stores a predicate as a `@purity(pure)`
/// function returning `bool` whose body is `return e;`, with this string
/// in [`FnDecl::annotations`]; its body is then a specification (checked
/// like a contract clause, quantifiers allowed), and the formatter prints
/// it back as a `pred`.
pub const PRED_ANNOTATION: &str = "pred";

/// The [`FnDecl::annotations`] entry of `@stub` (#268, since 1.6): the
/// function is an unfinished implementation. Its `@panics(never)` claim
/// (its own or its spec's) is deferred until the mark is removed, and so
/// is the claim of every `@panics(never)` function that calls it; a build
/// at V3, or a release build, fails while any `@stub` is left.
pub const STUB: &str = "stub";

/// The name prefix of a closure lifted to a free function by desugaring.
/// A closure inside a test is marked `is_test` (so it is removed with the
/// test) but is not a test itself.
pub const LAMBDA_PREFIX: &str = "__lambda_";

impl FnDecl {
    /// Canonical spelling retained for the formatter.
    pub fn stack_annotation(&self) -> Option<&str> {
        self.annotations
            .iter()
            .find(|a| a.starts_with("stack("))
            .map(String::as_str)
    }
    pub fn stack_limit(&self) -> Option<u64> {
        self.stack_annotation()?
            .strip_prefix("stack(<= ")?
            .strip_suffix(')')?
            .parse()
            .ok()
    }

    /// A test `fastc test` runs: `@test`, a function of a `test { }`
    /// block, or a `test "name" { }` block; not a closure lifted out of
    /// one.
    pub fn is_test_entry(&self) -> bool {
        self.is_test && !self.name.starts_with(LAMBDA_PREFIX)
    }

    /// Written as `pred name(args) = e;` (RFC 0023).
    pub fn is_pred(&self) -> bool {
        self.annotations.iter().any(|a| a == PRED_ANNOTATION)
    }

    /// The expression of a predicate, `e` in `pred name(args) = e;`.
    pub fn pred_body(&self) -> Option<&super::Expr> {
        if !self.is_pred() {
            return None;
        }
        match self.body.stmts.as_slice() {
            [super::Stmt::Return { value: Some(e), .. }] => Some(e),
            _ => None,
        }
    }

    /// Marked `@stub` (#268): an unfinished implementation.
    pub fn is_stub(&self) -> bool {
        self.annotations.iter().any(|a| a == STUB)
    }

    /// Written as `test "name" { ... }`.
    pub fn is_test_block(&self) -> bool {
        self.test_name.is_some() && self.name.starts_with(TEST_BLOCK_PREFIX)
    }

    /// Declared `@terminates` (#294, RFC 0018): every loop and recursive
    /// call it runs, and every function it calls, must be proven to
    /// terminate.
    pub fn claims_termination(&self) -> bool {
        self.annotations.iter().any(|a| a == TERMINATES)
    }
}

/// The [`FnDecl::annotations`] entry of `@terminates` (#294).
pub const TERMINATES: &str = "terminates";

/// `@implements(a::b::name)`: a reference to a `spec fn` (#24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementsAnnot {
    /// The path as written: the spec module (`a::b`, from
    /// `specs/a/b.fcs`) followed by the spec's name.
    pub path: Vec<String>,
    /// The span of the whole `@implements(...)` clause.
    pub span: Span,
}

impl ImplementsAnnot {
    /// The path as written, `a::b::name`.
    pub fn display(&self) -> String {
        self.path.join("::")
    }
}

/// A declared type parameter, e.g. the `T` in `fn id[T](x: T) -> T`.
///
/// Constraints take the form `[T: Bound1 + Bound2]`. Each bound is the name
/// of a trait the concrete type-argument must implement.
#[derive(Debug, Clone)]
pub struct TypeParam {
    pub name: String,
    /// Trait names this type parameter is bound by. Empty when unbounded.
    pub bounds: Vec<String>,
    pub span: Span,
}

/// Function parameter
#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

/// Struct declaration
#[derive(Debug, Clone)]
pub struct StructDecl {
    pub repr: Option<Repr>,
    pub name: String,
    /// Type parameters declared with `struct Name[A, B] { ... }`. Empty
    /// for non-generic structs; populated when the struct is generic.
    /// Specialization happens during mono — see `mono::monomorphize`.
    pub generics: Vec<TypeParam>,
    pub fields: Vec<Field>,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

/// Struct field
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
    /// `///` lines written above the field (since 1.6, RFC 0022).
    pub doc_comments: Vec<String>,
}

/// Enum declaration
#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub repr: Option<Repr>,
    pub name: String,
    /// Type parameters (`enum Tree[T] { ... }`, since 1.6, RFC 0011): each
    /// instantiation is monomorphized like a generic struct.
    pub generics: Vec<TypeParam>,
    pub variants: Vec<Variant>,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

/// Enum variant
#[derive(Debug, Clone)]
pub struct Variant {
    pub name: String,
    pub fields: Option<Vec<TypeExpr>>,
    pub span: Span,
    /// `///` lines written above the variant (since 1.6, RFC 0022).
    pub doc_comments: Vec<String>,
}

/// Constant declaration
#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: String,
    pub ty: TypeExpr,
    pub value: ConstExpr,
    pub span: Span,
    pub doc_comments: Vec<String>,
}

/// Opaque type declaration
#[derive(Debug, Clone)]
pub struct OpaqueDecl {
    pub name: String,
    pub span: Span,
    /// `///` lines written above the declaration (since 1.6, RFC 0022;
    /// before, `///` was kept only on top-level items).
    pub doc_comments: Vec<String>,
}

/// Extern block
#[derive(Debug, Clone)]
pub struct ExternBlock {
    pub abi: String,
    pub items: Vec<ExternItem>,
    pub span: Span,
}

/// Items inside an extern block
#[derive(Debug, Clone)]
pub enum ExternItem {
    Fn(FnProto),
    Struct(StructDecl),
    Enum(EnumDecl),
    Opaque(OpaqueDecl),
}

/// Function prototype (no body)
#[derive(Debug, Clone)]
pub struct FnProto {
    pub is_unsafe: bool,
    pub name: String,
    /// Type parameters; same shape as `FnDecl::generics`. Generic externs are
    /// rejected by the typechecker — they have no body to monomorphize.
    pub generics: Vec<TypeParam>,
    pub params: Vec<Param>,
    /// Declared with a trailing `...` (a variadic C function such as
    /// `printf`, #181, RFC 0004). Only extern prototypes can be variadic.
    pub variadic: bool,
    pub return_type: TypeExpr,
    pub span: Span,
    /// `///` lines written above the prototype: a trait method's, or since
    /// 1.6 (RFC 0022) an `extern` function's.
    pub doc_comments: Vec<String>,
}

/// Representation attribute
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repr {
    C,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
}

/// Use declaration for importing items
#[derive(Debug, Clone)]
pub struct UseDecl {
    /// Module path (e.g., ["mylib", "utils"])
    pub path: Vec<String>,
    /// Items to import
    pub items: UseItems,
    /// Source span
    pub span: Span,
}

/// What items are being imported
#[derive(Debug, Clone)]
pub enum UseItems {
    /// Import a single item: `use mylib::Vector;`
    Single(String),
    /// Import multiple items: `use mylib::{Vector, Point};`
    Multiple(Vec<String>),
    /// Import all items: `use mylib::*;`
    Glob,
    /// Import the module itself: `use mylib;`
    Module,
}

/// Module declaration
#[derive(Debug, Clone)]
pub struct ModDecl {
    /// Visibility (true if public)
    pub is_pub: bool,
    /// Module name
    pub name: String,
    /// Inline module body, or None to load from file
    pub body: Option<Vec<Item>>,
    /// Source span
    pub span: Span,
    /// Module header parsed from `//!` lines at the start of the body.
    /// `None` when no `//!` lines were present. `module_graph::validate`
    /// either requires this set (in strict mode) or treats absence as
    /// a legacy module that compiles untouched.
    pub header: Option<ModuleHeader>,
    /// True for a `mod name { ... }` written inline, false for a
    /// `mod name;` (whose body the module loader fills in from a file).
    /// Strict module mode (#171) requires a header on inline modules only.
    pub inline: bool,
}

/// Module-level header parsed from `//! @key = "value"` lines at the
/// top of an inline `mod foo { ... }` body or a file-as-module file.
///
/// Stage 1.3 mandates `@module` / `@owns` / `@arch` / `@depends` /
/// `@threading` / `@invariants` when any `//!` line is present. The
/// module-graph pass validates uniqueness of `@owns`, exhaustiveness
/// of `@depends` (every `use mod::X` must point at a declared dep),
/// and `@arch` layering (lower layer can't depend on higher layer).
#[derive(Debug, Clone, Default)]
pub struct ModuleHeader {
    /// `@module = "name"` — display name. Often matches the decl name.
    pub module_name: Option<String>,
    /// `@owns = "ns1, ns2, ..."` — namespaces this module is the sole
    /// owner of. Validated globally unique across all modules.
    pub owns: Vec<String>,
    /// `@arch = "layer"` — architectural layer the module belongs to.
    /// Layering is enforced as a DAG by the module-graph pass.
    pub arch: Option<String>,
    /// `@depends = "dep1, dep2, ..."` — modules this one may import
    /// from. Every actual `use mod::X` must point inside this list.
    pub depends: Vec<String>,
    /// `@threading = "single | thread_safe | concurrent"`.
    pub threading: Option<String>,
    /// `@invariants = "..."` — free-text invariants. Multiple
    /// `@invariants` lines accumulate.
    pub invariants: Vec<String>,
    /// The raw `//!` lines as they appeared, preserved for
    /// `fastc explain` and `fastc fmt`.
    pub raw_lines: Vec<String>,
}
