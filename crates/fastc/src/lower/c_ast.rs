//! C AST definitions

/// A C source file
#[derive(Debug, Clone)]
pub struct CFile {
    pub includes: Vec<String>,
    pub forward_decls: Vec<CDecl>,
    pub type_defs: Vec<CDecl>,
    /// The writable static buffer of each `bytes("...")` literal, which a
    /// slice may be stored through (a C string literal may not be written).
    pub byte_buffers: Vec<CByteBuffer>,
    /// The static array of each `embed(...)` table (RFC 0026).
    pub tables: Vec<CTable>,
    /// File-scope constants (`const` items), emitted after the type
    /// definitions so their types are complete.
    pub consts: Vec<CConst>,
    pub fn_protos: Vec<CFnProto>,
    pub fn_defs: Vec<CFnDef>,
    /// Types every program compiled by this compiler defines alike: the
    /// prelude's (`Vec_u8`, `Str`, `Caps`) and the generated `opt` / `res`
    /// / slice structs. A header guards their definitions, so a C file can
    /// include the headers of several fastC libraries (#307).
    pub shared_types: std::collections::BTreeSet<String>,
    /// A guaranteed tail call to another function was lowered (RFC 0024):
    /// the C needs `__attribute__((musttail))`, and fails with `#error` on
    /// a compiler that has none.
    pub needs_musttail: bool,
}

impl CFile {
    pub fn new() -> Self {
        Self {
            includes: Vec::new(),
            forward_decls: Vec::new(),
            type_defs: Vec::new(),
            byte_buffers: Vec::new(),
            tables: Vec::new(),
            consts: Vec::new(),
            fn_protos: Vec::new(),
            fn_defs: Vec::new(),
            shared_types: std::collections::BTreeSet::new(),
            needs_musttail: false,
        }
    }
}

impl Default for CFile {
    fn default() -> Self {
        Self::new()
    }
}

/// C declarations
#[derive(Debug, Clone)]
pub enum CDecl {
    Struct {
        name: String,
        fields: Vec<CField>,
    },
    Typedef {
        name: String,
        ty: CType,
    },
    Enum {
        name: String,
        variants: Vec<String>,
    },
    /// An enum with payloads (RFC 0011): `typedef struct name { tag_type
    /// tag; union { struct { T0 _0; ... } member; ... } as; } name;`.
    /// Variants without data have no member.
    TaggedUnion {
        name: String,
        tag_type: String,
        members: Vec<(String, Vec<CType>)>,
    },
}

/// The storage of a `bytes("...")` literal: `static uint8_t name[] =
/// "...";`, writable, with static storage duration (#155: a slice can be
/// stored through, and a C string literal must not be written).
#[derive(Debug, Clone)]
pub struct CByteBuffer {
    /// The C name of the array.
    pub name: String,
    /// Its bytes (the literal), without the C string's NUL terminator in
    /// the slice's length.
    pub value: String,
}

/// The storage of an `embed(...)` table (RFC 0026): `static T name[N] =
/// { ... };`, decoded from the file at compile time. Writable static
/// storage like a byte buffer (a slice may be stored through); the type
/// checker refuses writes to the constant itself.
#[derive(Debug, Clone)]
pub struct CTable {
    /// The C name of the array.
    pub name: String,
    /// The element type: an integer, or a struct of integers.
    pub elem: CType,
    /// The element's fields, in order (one for an integer element).
    pub scalars: Vec<crate::embed::Scalar>,
    /// The element is a struct (each element is a brace initializer).
    pub record: bool,
    /// The file's contents: `count` elements, packed, little-endian.
    pub data: std::sync::Arc<[u8]>,
    /// The number of elements.
    pub count: usize,
}

/// A file-scope constant: `static T const name = value;`
#[derive(Debug, Clone)]
pub struct CConst {
    pub name: String,
    pub ty: CType,
    /// Fully folded initializer (a C constant expression).
    pub value: CExpr,
    /// Declared at the root of the file being compiled: part of a
    /// library's API, so `--emit-header` puts it in the header (#307).
    pub exported: bool,
}

/// C struct field
#[derive(Debug, Clone)]
pub struct CField {
    pub name: String,
    pub ty: CType,
}

/// C function prototype
#[derive(Debug, Clone)]
pub struct CFnProto {
    pub name: String,
    pub params: Vec<CParam>,
    /// Ends in `, ...` (a variadic extern, #181).
    pub variadic: bool,
    pub return_type: CType,
}

/// C function definition
#[derive(Debug, Clone)]
pub struct CFnDef {
    pub name: String,
    pub params: Vec<CParam>,
    pub return_type: CType,
    pub body: Vec<CStmt>,
    /// J1 (stage 2.0 hardening): 1-based source line of the originating
    /// `fn` declaration in the input `.fc` file, plus the file's
    /// pathname. When both are set, the emitter prepends a
    /// `#line N "<file>"` C preprocessor directive so gdb / lldb
    /// stack traces and breakpoints land on fastC source lines
    /// instead of the generated C. `None` for synthetically-lifted
    /// functions (closure lambdas, generated drop/clone glue)
    /// where there's no meaningful user source line.
    pub source_line: Option<u32>,
    pub source_file: Option<String>,
    /// Has external linkage (#307): `main`, or a `pub fn` at the root of
    /// the file being compiled (its methods and generic instances
    /// included). Every other function (the prelude's, a module's, a
    /// private one, a lifted closure) is `static`, so two fastC libraries
    /// linked into one program never collide.
    pub exported: bool,
    /// The preconditions an `@export_checked` function (RFC 0024) checks
    /// on entry, as fastC source, for the comment above its prototype in
    /// the generated header. Empty for every other function.
    pub checked_entry: Vec<String>,
}

/// C function parameter
#[derive(Debug, Clone)]
pub struct CParam {
    pub name: String,
    pub ty: CType,
}

/// C types
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CType {
    Void,
    Bool,
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Float,
    Double,
    /// `f32ieee` (RFC 0020): a C `float` whose division never traps.
    FloatIeee,
    /// `f64ieee` (RFC 0020): a C `double` whose division never traps.
    DoubleIeee,
    SizeT,
    PtrDiffT,
    Ptr(Box<CType>),      // T* (mutable pointer)
    ConstPtr(Box<CType>), // const T* (immutable pointer)
    Array(Box<CType>, usize),
    Slice(Box<CType>),
    Opt(Box<CType>),             // fc_opt_T struct { bool has_value; T value; }
    Res(Box<CType>, Box<CType>), // fc_res_T_E struct { bool is_ok; union { T ok; E err; } data; }
    Named(String),
    /// Function pointer type: emitted via a synthesized typedef so the
    /// emitter doesn't have to weave the variable name into the middle
    /// of a C declaration (`int32_t (*name)(int32_t)`).
    FnPtr {
        params: Vec<CType>,
        ret: Box<CType>,
    },
}

/// C statements
#[derive(Debug, Clone)]
pub enum CStmt {
    VarDecl {
        name: String,
        ty: CType,
        init: Option<CExpr>,
    },
    Assign {
        lhs: CExpr,
        rhs: CExpr,
    },
    If {
        cond: CExpr,
        then: Vec<CStmt>,
        else_: Option<Vec<CStmt>>,
    },
    While {
        cond: CExpr,
        body: Vec<CStmt>,
    },
    For {
        init: Option<Box<CStmt>>,
        cond: Option<CExpr>,
        step: Option<CExpr>,
        body: Vec<CStmt>,
    },
    Return(Option<CExpr>),
    Expr(CExpr),
    Block(Vec<CStmt>),
    Goto(String),
    Label(String),
    /// `become f(args);` to another function (RFC 0024): `return f(args);`
    /// marked `FC_MUSTTAIL` (`__attribute__((musttail))`), so the callee
    /// reuses this frame. `void` when the functions return nothing (C
    /// Wpedantic objects to `return` of a void call, so it is silenced).
    TailCall {
        call: CExpr,
        void: bool,
    },
    Switch {
        expr: CExpr,
        cases: Vec<(CExpr, Vec<CStmt>)>,
        default: Option<Vec<CStmt>>,
    },
    Break,
    Continue,
    /// J2 (stage 2.0 hardening): a `#line N "<file>"` C preprocessor
    /// directive. Lower inserts these before each user statement so
    /// gdb / lldb breakpoints land on the originating fastC line,
    /// not on whichever C line the lowered statement happened to
    /// occupy. Synthesizes nothing at runtime — the C preprocessor
    /// consumes the directive before the C compiler ever sees it.
    SourceMark {
        line: u32,
        file: String,
    },
    /// A function body lowered by an earlier build of the same program
    /// and replayed from its module's record (RFC 0015, #231): the C the
    /// emitter wrote for it, with what each whole-file pass reads of it.
    /// The only statement of its function's body.
    Verbatim(std::sync::Arc<Verbatim>),
}

/// A function body replayed as emitted ([`CStmt::Verbatim`]). Each field
/// besides `text` is what one pass over the whole C file collects from
/// the body, computed by that pass's own walker when the body was
/// lowered, so the file built around it is the one a build that lowers
/// the body gets.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Verbatim {
    /// The statements as the emitter writes them, one level indented.
    pub text: String,
    /// The names prelude pruning follows ([`super::prune`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
    /// The identifiers the emitter keeps constants and buffers for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used: Vec<String>,
    /// The `slice` / `opt` / `res` instances it names, by struct name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generics: Vec<(String, CType)>,
    /// The function-pointer types it names, in the order the emitter's
    /// typedef pass meets them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fn_ptrs: Vec<CType>,
}

/// C expressions
#[derive(Debug, Clone)]
pub enum CExpr {
    IntLit(String),
    FloatLit(String),
    BoolLit(bool),
    StringLit(String),
    Ident(String),
    Binary {
        op: CBinOp,
        lhs: Box<CExpr>,
        rhs: Box<CExpr>,
    },
    Unary {
        op: CUnaryOp,
        operand: Box<CExpr>,
    },
    Call {
        func: Box<CExpr>,
        args: Vec<CExpr>,
    },
    Field {
        base: Box<CExpr>,
        field: String,
    },
    Deref(Box<CExpr>),
    AddrOf(Box<CExpr>),
    Index {
        base: Box<CExpr>,
        index: Box<CExpr>,
    },
    Cast {
        ty: CType,
        expr: Box<CExpr>,
    },
    SizeOf(CType),
    Paren(Box<CExpr>),
    Compound {
        ty: CType,
        fields: Vec<(String, CExpr)>,
    },
    /// `{a, b, c}`: the initializer of an array (RFC 0022), only as a
    /// declaration's initializer.
    InitList(Vec<CExpr>),
}

/// C binary operators
#[derive(Debug, Clone, Copy)]
pub enum CBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

/// C unary operators
#[derive(Debug, Clone, Copy)]
pub enum CUnaryOp {
    Neg,
    Not,
    BitNot,
}
