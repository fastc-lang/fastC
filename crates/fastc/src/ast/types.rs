//! Type AST nodes

use super::Span;

/// A type expression
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    /// Primitive types: i8, i16, i32, i64, u8, u16, u32, u64, f32, f64, bool, usize, isize
    Primitive(PrimitiveType),
    /// Named type (struct, enum, alias, or type parameter).
    ///
    /// Plain `Foo` parses to `Named("Foo")` with `type_args = []`. A generic
    /// instantiation `Foo[i32, bool]` carries the type arguments in
    /// `type_args`. Type parameters in scope (the `T` inside a generic fn
    /// body) also use this variant; the resolver distinguishes them.
    Named(String),
    /// Named type with explicit type arguments, e.g. `Pair[i32, f64]`.
    /// Kept as a separate variant so existing `Named(String)` code paths
    /// remain unchanged when generics are not in play.
    NamedGeneric(String, Vec<TypeExpr>),
    /// ref(T) - non-null immutable reference
    Ref(Box<TypeExpr>),
    /// mref(T) - non-null mutable reference
    Mref(Box<TypeExpr>),
    /// raw(T) - nullable raw pointer (immutable)
    Raw(Box<TypeExpr>),
    /// rawm(T) - nullable raw pointer (mutable)
    Rawm(Box<TypeExpr>),
    /// own(T) - owning pointer
    Own(Box<TypeExpr>),
    /// slice(T) - view over contiguous elements
    Slice(Box<TypeExpr>),
    /// arr(T, N) - fixed-size array
    Arr(Box<TypeExpr>, Box<super::ConstExpr>),
    /// opt(T) - optional value
    Opt(Box<TypeExpr>),
    /// res(T, E) - result type
    Res(Box<TypeExpr>, Box<TypeExpr>),
    /// fn(...) -> T or unsafe fn(...) -> T
    Fn {
        is_unsafe: bool,
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
    },
    /// `untrusted(T)` (since 1.6, RFC 0025): a `T` that came from a peer
    /// (a socket, a file, another process, a foreign function) and has not
    /// been validated. Outside a `@validator` function it can only be
    /// copied, passed where `untrusted(T)` is expected, projected (a field,
    /// an element, a dereference: each is untrusted too) and measured
    /// (`.len`); see `crate::untrusted`. The type checker erases it once
    /// the program is accepted, so no later pass sees it.
    Untrusted(Box<TypeExpr>),
    /// void (return type only)
    Void,
    /// The type of a `let x = e;` binding written without one (since 1.6,
    /// RFC 0010). Only the parser produces it, and only as a local's type;
    /// the type checker replaces it with the initializer's type before any
    /// later pass runs (see `crate::elaborate`).
    Infer,
}

/// Primitive types
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    /// `f32ieee` (RFC 0020): binary32 with IEEE 754 semantics throughout;
    /// division by zero gives an infinity or NaN instead of trapping.
    F32Ieee,
    /// `f64ieee` (RFC 0020): binary64 with IEEE 754 semantics throughout.
    F64Ieee,
    Bool,
    Usize,
    Isize,
}

/// A type expression with span information
#[derive(Debug, Clone)]
pub struct SpannedType {
    pub ty: TypeExpr,
    pub span: Span,
}

impl PrimitiveType {
    /// The keyword this type is written as in fastC source.
    pub fn name(self) -> &'static str {
        match self {
            PrimitiveType::I8 => "i8",
            PrimitiveType::I16 => "i16",
            PrimitiveType::I32 => "i32",
            PrimitiveType::I64 => "i64",
            PrimitiveType::U8 => "u8",
            PrimitiveType::U16 => "u16",
            PrimitiveType::U32 => "u32",
            PrimitiveType::U64 => "u64",
            PrimitiveType::F32 => "f32",
            PrimitiveType::F64 => "f64",
            PrimitiveType::F32Ieee => "f32ieee",
            PrimitiveType::F64Ieee => "f64ieee",
            PrimitiveType::Bool => "bool",
            PrimitiveType::Usize => "usize",
            PrimitiveType::Isize => "isize",
        }
    }

    /// Is this one of the four float types (`f32`, `f64`, `f32ieee`,
    /// `f64ieee`)?
    pub fn is_float(self) -> bool {
        matches!(
            self,
            PrimitiveType::F32
                | PrimitiveType::F64
                | PrimitiveType::F32Ieee
                | PrimitiveType::F64Ieee
        )
    }

    /// Is this an IEEE-mode float (`f32ieee`, `f64ieee`, RFC 0020), whose
    /// division never traps?
    pub fn is_ieee_float(self) -> bool {
        matches!(self, PrimitiveType::F32Ieee | PrimitiveType::F64Ieee)
    }

    /// The width of a float type in bits (32 or 64), `None` for the rest.
    pub fn float_bits(self) -> Option<u32> {
        match self {
            PrimitiveType::F32 | PrimitiveType::F32Ieee => Some(32),
            PrimitiveType::F64 | PrimitiveType::F64Ieee => Some(64),
            _ => None,
        }
    }
}

impl std::fmt::Display for PrimitiveType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Renders a type the way it is written in fastC source (`ref(i32)`,
/// `arr(u8, 16)`, `fn(i32) -> bool`), for diagnostics.
impl std::fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn list(f: &mut std::fmt::Formatter<'_>, items: &[TypeExpr]) -> std::fmt::Result {
            for (i, t) in items.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{}", t)?;
            }
            Ok(())
        }
        match self {
            TypeExpr::Primitive(p) => write!(f, "{}", p),
            TypeExpr::Named(n) => f.write_str(n),
            TypeExpr::NamedGeneric(n, args) => {
                write!(f, "{}[", n)?;
                list(f, args)?;
                f.write_str("]")
            }
            TypeExpr::Ref(t) => write!(f, "ref({})", t),
            TypeExpr::Mref(t) => write!(f, "mref({})", t),
            TypeExpr::Raw(t) => write!(f, "raw({})", t),
            TypeExpr::Rawm(t) => write!(f, "rawm({})", t),
            TypeExpr::Own(t) => write!(f, "own({})", t),
            TypeExpr::Slice(t) => write!(f, "slice({})", t),
            TypeExpr::Arr(t, n) => match n.as_ref() {
                super::ConstExpr::IntLit(v) => write!(f, "arr({}, {})", t, v),
                _ => write!(f, "arr({}, _)", t),
            },
            TypeExpr::Opt(t) => write!(f, "opt({})", t),
            TypeExpr::Untrusted(t) => write!(f, "untrusted({})", t),
            TypeExpr::Res(a, b) => write!(f, "res({}, {})", a, b),
            TypeExpr::Fn {
                is_unsafe,
                params,
                ret,
            } => {
                if *is_unsafe {
                    f.write_str("unsafe ")?;
                }
                f.write_str("fn(")?;
                list(f, params)?;
                write!(f, ") -> {}", ret)
            }
            TypeExpr::Void => f.write_str("void"),
            TypeExpr::Infer => f.write_str("_"),
        }
    }
}

/// The prelude's text type, `Str` (a `Vec[u8]` in its `data` field).
pub const STR_TYPE: &str = "Str";

/// The prelude's vector type, `Vec[T]`.
pub const VEC_TYPE: &str = "Vec";

/// The element type of a `Vec[T]` (`T`) or a `Str` (`u8`), or of a
/// `ref` / `mref` of one: what `at(v, i)` reads in a contract clause and
/// what `v.len` counts (RFC 0017, since 1.6). `None` for anything else.
pub fn container_elem(ty: &TypeExpr) -> Option<TypeExpr> {
    let core = match ty {
        TypeExpr::Ref(inner) | TypeExpr::Mref(inner) => inner.as_ref(),
        other => other,
    };
    match core {
        TypeExpr::NamedGeneric(name, args) if name == VEC_TYPE && args.len() == 1 => {
            Some(args[0].clone())
        }
        TypeExpr::Named(name) if name == STR_TYPE => Some(TypeExpr::Primitive(PrimitiveType::U8)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_display_as_fastc_source() {
        let cap = TypeExpr::Ref(Box::new(TypeExpr::Named("CapFsRead".into())));
        assert_eq!(cap.to_string(), "ref(CapFsRead)");
        let f = TypeExpr::Fn {
            is_unsafe: false,
            params: vec![
                cap,
                TypeExpr::Raw(Box::new(TypeExpr::Primitive(PrimitiveType::U8))),
            ],
            ret: Box::new(TypeExpr::Primitive(PrimitiveType::I32)),
        };
        assert_eq!(f.to_string(), "fn(ref(CapFsRead), raw(u8)) -> i32");
        let generic = TypeExpr::NamedGeneric(
            "Vec".into(),
            vec![TypeExpr::Opt(Box::new(TypeExpr::Primitive(
                PrimitiveType::Usize,
            )))],
        );
        assert_eq!(generic.to_string(), "Vec[opt(usize)]");
    }
}
