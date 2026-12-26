//! Token definitions for FastC

use logos::Logos;
use std::fmt;

/// Source span (byte offsets)
pub type Span = std::ops::Range<usize>;

/// A token with its span
#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

impl<T> Spanned<T> {
    pub fn new(node: T, span: Span) -> Self {
        Self { node, span }
    }
}

/// All tokens in the FastC language
#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(skip r"[ \t\r\n\f]+")]
pub enum Token {
    // Comments (captured for formatting)
    #[regex(r"//[^\n]*", |lex| lex.slice().to_string())]
    LineComment(String),

    #[regex(r"/\*[^*]*\*+(?:[^/*][^*]*\*+)*/", |lex| lex.slice().to_string())]
    BlockComment(String),

    // Keywords
    #[token("fn")]
    Fn,
    #[token("let")]
    Let,
    #[token("const")]
    Const,
    #[token("return")]
    Return,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("while")]
    While,
    #[token("for")]
    For,
    #[token("switch")]
    Switch,
    #[token("case")]
    Case,
    #[token("default")]
    Default,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("defer")]
    Defer,
    #[token("unsafe")]
    Unsafe,
    #[token("struct")]
    Struct,
    #[token("enum")]
    Enum,
    #[token("opaque")]
    Opaque,
    #[token("extern")]
    Extern,
    #[token("use")]
    Use,
    #[token("mod")]
    Mod,
    #[token("pub")]
    Pub,
    #[token("impl")]
    Impl,
    #[token("trait")]
    Trait,

    // Type keywords
    #[token("void")]
    Void,
    #[token("bool")]
    Bool,
    #[token("i8")]
    I8,
    #[token("i16")]
    I16,
    #[token("i32")]
    I32,
    #[token("i64")]
    I64,
    #[token("u8")]
    U8,
    #[token("u16")]
    U16,
    #[token("u32")]
    U32,
    #[token("u64")]
    U64,
    #[token("f32")]
    F32,
    #[token("f64")]
    F64,
    #[token("f32ieee")]
    F32Ieee,
    #[token("f64ieee")]
    F64Ieee,
    #[token("usize")]
    Usize,
    #[token("isize")]
    Isize,

    // Type constructors
    #[token("ref")]
    Ref,
    #[token("mref")]
    Mref,
    #[token("raw")]
    Raw,
    #[token("rawm")]
    Rawm,
    #[token("own")]
    Own,
    #[token("untrusted")]
    Untrusted,
    #[token("slice")]
    Slice,
    #[token("arr")]
    Arr,
    #[token("opt")]
    Opt,
    #[token("res")]
    Res,

    // Builtin functions
    #[token("addr")]
    Addr,
    #[token("addrm")]
    AddrM,
    #[token("deref")]
    Deref,
    #[token("at")]
    At,
    #[token("cast")]
    Cast,
    #[token("sizeof")]
    SizeOf,
    #[token("cstr")]
    Cstr,
    #[token("bytes")]
    Bytes,
    #[token("discard")]
    Discard,
    #[token("none")]
    None,
    #[token("some")]
    Some,
    #[token("ok")]
    Ok_,
    #[token("err")]
    Err_,
    #[token("is_some")]
    IsSome,
    #[token("is_none")]
    IsNone,
    #[token("is_ok")]
    IsOk,
    #[token("is_err")]
    IsErr,
    #[token("unwrap")]
    Unwrap,
    #[token("unwrap_or")]
    UnwrapOr,
    #[token("unwrap_err")]
    UnwrapErr,
    #[token("unwrap_checked")]
    UnwrapChecked,
    // Float builtins (RFC 0020)
    #[token("is_nan")]
    IsNan,
    #[token("is_finite")]
    IsFinite,
    #[token("signbit")]
    Signbit,
    #[token("bit_cast")]
    BitCast,
    // Integer building blocks (RFC 0024)
    #[token("mul_hi")]
    MulHi,
    // Guaranteed tail call (RFC 0024)
    #[token("become")]
    Become,
    // Reserved since 2.0 for 2.1 features (RFC 0031): no production
    // accepts them yet, and none can be a name ([`RESERVED_KEYWORDS`]).
    #[token("capture")]
    Capture,
    #[token("dyn")]
    Dyn,
    #[token("frozen")]
    Frozen,
    #[token("view")]
    View,

    // Conversion helpers
    #[token("to_raw")]
    ToRaw,
    #[token("to_rawm")]
    ToRawm,
    #[token("from_raw")]
    FromRaw,
    #[token("from_rawm")]
    FromRawm,
    #[token("from_raw_unchecked")]
    FromRawUnchecked,
    #[token("from_rawm_unchecked")]
    FromRawmUnchecked,

    // Boolean literals
    #[token("true")]
    True,
    #[token("false")]
    False,

    // Literals
    #[regex(r"[0-9][0-9_]*", |lex| lex.slice().replace('_', "").parse::<i128>().ok())]
    IntLit(i128),

    #[regex(r"0x[0-9a-fA-F][0-9a-fA-F_]*", parse_hex)]
    HexLit(i128),

    #[regex(r"0b[01][01_]*", parse_binary)]
    BinLit(i128),

    #[regex(r"0o[0-7][0-7_]*", parse_octal)]
    OctLit(i128),

    #[regex(r"[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9]+)?", |lex| lex.slice().replace('_', "").parse::<f64>().ok())]
    #[regex(r"[0-9][0-9_]*[eE][+-]?[0-9]+", |lex| lex.slice().replace('_', "").parse::<f64>().ok())]
    FloatLit(f64),

    #[regex(r#""([^"\\]|\\.)*""#, parse_string)]
    StringLit(String),

    /// A character literal, `'a'`, `'\n'`, `'\u{E9}'` (since 1.6, RFC
    /// 0022): the code point it spells. It is an integer literal written
    /// as a character, and is typed like one.
    #[regex(r"'([^'\\\n]|\\[^\n])([^'\\\n]|\\[^\n])*'", parse_char)]
    CharLit(u32),

    // Identifier
    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_string())]
    Ident(String),

    // Attribute
    #[token("@repr")]
    AtRepr,
    #[token("@stack")]
    AtStack,
    #[token("@noalloc")]
    AtNoalloc,
    #[token("@nodiverg")]
    AtNodiverg,
    #[token("@validator")]
    AtValidator,
    #[token("@pure")]
    AtPure,
    /// `@stub` (since 1.6, #268): an unfinished implementation.
    #[token("@stub")]
    AtStub,
    #[token("@requires")]
    AtRequires,
    #[token("@ensures")]
    AtEnsures,
    #[token("@mem")]
    AtMem,
    #[token("@panics")]
    AtPanics,
    #[token("@purity")]
    AtPurity,
    #[token("@complexity")]
    AtComplexity,
    #[token("@test")]
    AtTest,
    #[token("@verify")]
    AtVerify,
    #[token("@implements")]
    AtImplements,
    #[token("@example")]
    AtExample,
    #[token("@export_checked")]
    AtExportChecked,
    #[token("@assert")]
    AtAssert,
    #[token("@invariant")]
    AtInvariant,
    #[token("@alloc")]
    AtAlloc,
    #[token("@decreases")]
    AtDecreases,
    #[token("@terminates")]
    AtTerminates,
    /// An annotation reserved since 2.0 for a later release (RFC 0031,
    /// [`RESERVED_ANNOTATIONS`]), without the `@`. The parser rejects it.
    #[regex(
        "@(private|packed|align|bits|depends|globals|declassify|always|eventually|realtime|draft|step|steps)",
        |lex| lex.slice()[1..].to_string()
    )]
    AtReserved(String),
    /// `@overflow(wrap)` (RFC 0033): unsigned arithmetic wraps.
    #[token("@overflow")]
    AtOverflow,

    // Operators
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,

    #[token("==")]
    EqEq,
    #[token("!=")]
    NotEq,
    #[token("<")]
    Lt,
    #[token("<=")]
    LtEq,
    #[token(">")]
    Gt,
    #[token(">=")]
    GtEq,

    #[token("&&")]
    AndAnd,
    #[token("||")]
    OrOr,
    #[token("!")]
    Not,

    #[token("&")]
    And,
    #[token("|")]
    Or,
    #[token("^")]
    Caret,
    #[token("~")]
    Tilde,
    #[token("<<")]
    Shl,
    #[token(">>")]
    Shr,

    #[token("=")]
    Eq,
    // Compound assignment (since 1.6, RFC 0010): `x op= e` is `x = (x op e)`.
    #[token("+=")]
    PlusEq,
    #[token("-=")]
    MinusEq,
    #[token("*=")]
    StarEq,
    #[token("/=")]
    SlashEq,
    #[token("%=")]
    PercentEq,
    #[token("&=")]
    AndEq,
    #[token("|=")]
    OrEq,
    #[token("^=")]
    CaretEq,
    #[token("<<=")]
    ShlEq,
    #[token(">>=")]
    ShrEq,

    // Punctuation
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token(",")]
    Comma,
    #[token(":")]
    Colon,
    #[token(";")]
    Semi,
    #[token(".")]
    Dot,
    #[token("...")]
    Ellipsis,
    /// `..`: the half-open range of a bounded quantifier,
    /// `forall(i in lo..hi, p)` (since 1.6, RFC 0012).
    #[token("..")]
    DotDot,
    #[token("->")]
    Arrow,
    /// `=>`, between a `match` arm's pattern and its block (since 1.6).
    #[token("=>")]
    FatArrow,
    #[token("::")]
    ColonColon,

    /// A string literal with an escape fastC does not support, such as
    /// `"\xff"` (#246): the message says which. The lexer produces it in
    /// place of the literal, and the parser reports it as an error.
    InvalidString(String),

    /// A character literal that is not valid (an unknown escape, more
    /// than one character, a surrogate, `''`, no closing quote): the
    /// message says why (RFC 0022). The parser reports it.
    InvalidChar(String),

    // Special
    Eof,
}

/// The hard keywords 2.0 reserves for 2.1 (RFC 0031), each with the
/// feature it is for. No production accepts them in 2.0; `fastc fix`
/// renames an identifier spelled like one (`view` to `view_2`).
pub const RESERVED_KEYWORDS: &[(&str, &str)] = &[
    ("capture", "capturing closures"),
    ("dyn", "trait objects"),
    ("frozen", "frozen values"),
    ("view", "views and iteration"),
];

/// The annotations 2.0 reserves for a later release (RFC 0031), each
/// with the feature it is for.
pub const RESERVED_ANNOTATIONS: &[(&str, &str)] = &[
    ("private", "engine data types"),
    ("packed", "engine data types"),
    ("align", "engine data types"),
    ("bits", "engine data types"),
    ("depends", "information flow"),
    ("globals", "information flow"),
    ("declassify", "information flow"),
    ("always", "state machines"),
    ("eventually", "state machines"),
    ("realtime", "parallelism"),
    ("draft", "reusable specs"),
    ("step", "reusable specs"),
    ("steps", "reusable specs"),
];

/// The type names 2.0 reserves for the prelude of a later release (RFC
/// 0031): capability types and `Handle[T]`. A program can't define a
/// type, trait or type parameter with one of these names.
pub const RESERVED_TYPE_NAMES: &[(&str, &str)] = &[
    ("CapThread", "threads"),
    ("CapAlloc", "allocation accounts"),
    ("CapMemoryPressure", "memory pressure notifications"),
    ("CapLocalIpc", "local IPC"),
    ("CapHandleTransfer", "handle transfer"),
    ("CapSignalWatch", "signal watching"),
    ("CapExecMemory", "executable memory"),
    ("Handle", "checked handles, `Handle[T]`"),
];

impl Token {
    /// A reserved 2.1 keyword (RFC 0031): its spelling and its feature.
    pub fn reserved_keyword(&self) -> Option<(&'static str, &'static str)> {
        let word = match self {
            Token::Capture => "capture",
            Token::Dyn => "dyn",
            Token::Frozen => "frozen",
            Token::View => "view",
            _ => return None,
        };
        RESERVED_KEYWORDS.iter().copied().find(|(w, _)| *w == word)
    }
}

/// The escapes a string literal may contain, for diagnostics.
pub const STRING_ESCAPES: &str = "\\n (newline), \\r, \\t, \\0, \\\\ and \\\"";

/// Why the string literal `slice` (quotes included) is not valid, if it
/// isn't: its first unsupported escape (since 1.6, #246; before, an
/// unknown escape was kept as its two characters, so `bytes("\xff")` was
/// four bytes).
pub fn string_literal_error(slice: &str) -> Option<String> {
    let inner = slice.strip_prefix('"')?.strip_suffix('"')?;
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'r' | 't' | '0' | '\\' | '"') => {}
                Some(other) => {
                    return Some(format!("unknown escape `\\{}` in a string literal", other));
                }
                None => return Some("a string literal ends in a lone `\\`".to_string()),
            }
        }
    }
    None
}

/// The escapes a character literal may contain, for diagnostics.
pub const CHAR_ESCAPES: &str =
    "\\n, \\r, \\t, \\0, \\\\, \\', \\\" and \\u{...} (1 to 6 hex digits)";

/// The code point a character literal spells (`slice` includes the
/// quotes), or why it spells none (RFC 0022). Exactly one Unicode scalar
/// value: a character, or one escape from [`CHAR_ESCAPES`]. A surrogate
/// (`'\u{D800}'`) is not a scalar value; write it as an integer.
pub fn char_literal_value(slice: &str) -> Result<u32, String> {
    let inner = slice
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .filter(|_| slice.len() >= 2)
        .ok_or_else(|| "a character literal has no closing `'`".to_string())?;
    let mut chars = inner.chars();
    let value = match chars.next() {
        None => return Err("an empty character literal `''`".to_string()),
        Some('\\') => match chars.next() {
            Some('n') => 0x0A,
            Some('r') => 0x0D,
            Some('t') => 0x09,
            Some('0') => 0,
            Some('\\') => 0x5C,
            Some('\'') => 0x27,
            Some('"') => 0x22,
            Some('u') => {
                let rest: String = chars.by_ref().collect();
                let digits = rest
                    .strip_prefix('{')
                    .and_then(|r| r.strip_suffix('}'))
                    .ok_or_else(|| {
                        "`\\u` is written `\\u{...}` with 1 to 6 hex digits".to_string()
                    })?;
                if digits.is_empty()
                    || digits.len() > 6
                    || !digits.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Err(format!("`\\u{{{}}}` is not 1 to 6 hex digits", digits));
                }
                let v = u32::from_str_radix(digits, 16).unwrap_or(u32::MAX);
                if (0xD800..=0xDFFF).contains(&v) {
                    return Err(format!(
                        "`\\u{{{}}}` is a surrogate, not a Unicode scalar value",
                        digits
                    ));
                }
                if v > 0x10FFFF {
                    return Err(format!(
                        "`\\u{{{}}}` is above U+10FFFF, the last code point",
                        digits
                    ));
                }
                return Ok(v);
            }
            Some(other) => {
                return Err(format!(
                    "unknown escape `\\{}` in a character literal",
                    other
                ));
            }
            None => return Err("a character literal ends in a lone `\\`".to_string()),
        },
        Some(c) => c as u32,
    };
    if chars.next().is_some() {
        return Err(format!(
            "a character literal holds one character, but `{}` holds more",
            slice
        ));
    }
    Ok(value)
}

fn parse_char(lex: &mut logos::Lexer<Token>) -> Option<u32> {
    char_literal_value(lex.slice()).ok()
}

fn parse_hex(lex: &mut logos::Lexer<Token>) -> Option<i128> {
    let s = lex.slice();
    let s = s.strip_prefix("0x").unwrap_or(s);
    i128::from_str_radix(&s.replace('_', ""), 16).ok()
}

fn parse_binary(lex: &mut logos::Lexer<Token>) -> Option<i128> {
    let s = lex.slice();
    let s = s.strip_prefix("0b").unwrap_or(s);
    i128::from_str_radix(&s.replace('_', ""), 2).ok()
}

fn parse_octal(lex: &mut logos::Lexer<Token>) -> Option<i128> {
    let s = lex.slice();
    let s = s.strip_prefix("0o").unwrap_or(s);
    i128::from_str_radix(&s.replace('_', ""), 8).ok()
}

fn parse_string(lex: &mut logos::Lexer<Token>) -> Option<String> {
    let s = lex.slice();
    // Remove quotes
    let s = &s[1..s.len() - 1];
    // Process escape sequences
    let mut result = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                Some('t') => result.push('\t'),
                Some('0') => result.push('\0'),
                Some('\\') => result.push('\\'),
                Some('"') => result.push('"'),
                // Any other escape is an error (#246), reported by the
                // parser from `Token::InvalidString`.
                Some(_) | None => return None,
            }
        } else {
            result.push(c);
        }
    }
    Some(result)
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::LineComment(s) => write!(f, "{}", s),
            Token::BlockComment(s) => write!(f, "{}", s),
            Token::Fn => write!(f, "fn"),
            Token::Let => write!(f, "let"),
            Token::Const => write!(f, "const"),
            Token::Return => write!(f, "return"),
            Token::If => write!(f, "if"),
            Token::Else => write!(f, "else"),
            Token::While => write!(f, "while"),
            Token::For => write!(f, "for"),
            Token::Switch => write!(f, "switch"),
            Token::Case => write!(f, "case"),
            Token::Default => write!(f, "default"),
            Token::Break => write!(f, "break"),
            Token::Continue => write!(f, "continue"),
            Token::Defer => write!(f, "defer"),
            Token::Unsafe => write!(f, "unsafe"),
            Token::Struct => write!(f, "struct"),
            Token::Impl => write!(f, "impl"),
            Token::Trait => write!(f, "trait"),
            Token::Enum => write!(f, "enum"),
            Token::Opaque => write!(f, "opaque"),
            Token::Extern => write!(f, "extern"),
            Token::Use => write!(f, "use"),
            Token::Mod => write!(f, "mod"),
            Token::Pub => write!(f, "pub"),
            Token::Void => write!(f, "void"),
            Token::Bool => write!(f, "bool"),
            Token::I8 => write!(f, "i8"),
            Token::I16 => write!(f, "i16"),
            Token::I32 => write!(f, "i32"),
            Token::I64 => write!(f, "i64"),
            Token::U8 => write!(f, "u8"),
            Token::U16 => write!(f, "u16"),
            Token::U32 => write!(f, "u32"),
            Token::U64 => write!(f, "u64"),
            Token::F32 => write!(f, "f32"),
            Token::F64 => write!(f, "f64"),
            Token::F32Ieee => write!(f, "f32ieee"),
            Token::F64Ieee => write!(f, "f64ieee"),
            Token::Usize => write!(f, "usize"),
            Token::Isize => write!(f, "isize"),
            Token::Ref => write!(f, "ref"),
            Token::Mref => write!(f, "mref"),
            Token::Raw => write!(f, "raw"),
            Token::Rawm => write!(f, "rawm"),
            Token::Own => write!(f, "own"),
            Token::Untrusted => write!(f, "untrusted"),
            Token::Slice => write!(f, "slice"),
            Token::Arr => write!(f, "arr"),
            Token::Opt => write!(f, "opt"),
            Token::Res => write!(f, "res"),
            Token::Addr => write!(f, "addr"),
            Token::AddrM => write!(f, "addrm"),
            Token::Deref => write!(f, "deref"),
            Token::At => write!(f, "at"),
            Token::Cast => write!(f, "cast"),
            Token::SizeOf => write!(f, "sizeof"),
            Token::Cstr => write!(f, "cstr"),
            Token::Bytes => write!(f, "bytes"),
            Token::Discard => write!(f, "discard"),
            Token::None => write!(f, "none"),
            Token::Some => write!(f, "some"),
            Token::Ok_ => write!(f, "ok"),
            Token::Err_ => write!(f, "err"),
            Token::IsSome => write!(f, "is_some"),
            Token::IsNone => write!(f, "is_none"),
            Token::IsOk => write!(f, "is_ok"),
            Token::IsErr => write!(f, "is_err"),
            Token::Unwrap => write!(f, "unwrap"),
            Token::UnwrapOr => write!(f, "unwrap_or"),
            Token::UnwrapErr => write!(f, "unwrap_err"),
            Token::UnwrapChecked => write!(f, "unwrap_checked"),
            Token::IsNan => write!(f, "is_nan"),
            Token::IsFinite => write!(f, "is_finite"),
            Token::Signbit => write!(f, "signbit"),
            Token::BitCast => write!(f, "bit_cast"),
            Token::MulHi => write!(f, "mul_hi"),
            Token::Become => write!(f, "become"),
            Token::Capture => write!(f, "capture"),
            Token::Dyn => write!(f, "dyn"),
            Token::Frozen => write!(f, "frozen"),
            Token::View => write!(f, "view"),
            Token::ToRaw => write!(f, "to_raw"),
            Token::ToRawm => write!(f, "to_rawm"),
            Token::FromRaw => write!(f, "from_raw"),
            Token::FromRawm => write!(f, "from_rawm"),
            Token::FromRawUnchecked => write!(f, "from_raw_unchecked"),
            Token::FromRawmUnchecked => write!(f, "from_rawm_unchecked"),
            Token::True => write!(f, "true"),
            Token::False => write!(f, "false"),
            Token::IntLit(n) => write!(f, "{}", n),
            Token::HexLit(n) => write!(f, "0x{:x}", n),
            Token::BinLit(n) => write!(f, "0b{:b}", n),
            Token::OctLit(n) => write!(f, "0o{:o}", n),
            Token::FloatLit(n) => write!(f, "{}", n),
            Token::StringLit(s) => write!(f, "\"{}\"", s),
            Token::InvalidString(_) => write!(f, "<invalid string literal>"),
            Token::CharLit(c) => match char::from_u32(*c) {
                Some(ch) => write!(f, "'{}'", ch.escape_default()),
                None => write!(f, "'\\u{{{:x}}}'", c),
            },
            Token::InvalidChar(_) => write!(f, "<invalid character literal>"),
            Token::Ident(s) => write!(f, "{}", s),
            Token::AtRepr => write!(f, "@repr"),
            Token::AtStack => write!(f, "@stack"),
            Token::AtNoalloc => write!(f, "@noalloc"),
            Token::AtNodiverg => write!(f, "@nodiverg"),
            Token::AtValidator => write!(f, "@validator"),
            Token::AtExportChecked => write!(f, "@export_checked"),
            Token::AtPure => write!(f, "@pure"),
            Token::AtStub => write!(f, "@stub"),
            Token::AtRequires => write!(f, "@requires"),
            Token::AtEnsures => write!(f, "@ensures"),
            Token::AtMem => write!(f, "@mem"),
            Token::AtPanics => write!(f, "@panics"),
            Token::AtPurity => write!(f, "@purity"),
            Token::AtComplexity => write!(f, "@complexity"),
            Token::AtTest => write!(f, "@test"),
            Token::AtVerify => write!(f, "@verify"),
            Token::AtImplements => write!(f, "@implements"),
            Token::AtExample => write!(f, "@example"),
            Token::AtAssert => write!(f, "@assert"),
            Token::AtInvariant => write!(f, "@invariant"),
            Token::AtAlloc => write!(f, "@alloc"),
            Token::AtDecreases => write!(f, "@decreases"),
            Token::AtTerminates => write!(f, "@terminates"),
            Token::AtReserved(name) => write!(f, "@{}", name),
            Token::AtOverflow => write!(f, "@overflow"),
            Token::Plus => write!(f, "+"),
            Token::Minus => write!(f, "-"),
            Token::Star => write!(f, "*"),
            Token::Slash => write!(f, "/"),
            Token::Percent => write!(f, "%"),
            Token::EqEq => write!(f, "=="),
            Token::NotEq => write!(f, "!="),
            Token::Lt => write!(f, "<"),
            Token::LtEq => write!(f, "<="),
            Token::Gt => write!(f, ">"),
            Token::GtEq => write!(f, ">="),
            Token::AndAnd => write!(f, "&&"),
            Token::OrOr => write!(f, "||"),
            Token::Not => write!(f, "!"),
            Token::And => write!(f, "&"),
            Token::Or => write!(f, "|"),
            Token::Caret => write!(f, "^"),
            Token::Tilde => write!(f, "~"),
            Token::Shl => write!(f, "<<"),
            Token::Shr => write!(f, ">>"),
            Token::Eq => write!(f, "="),
            Token::PlusEq => write!(f, "+="),
            Token::MinusEq => write!(f, "-="),
            Token::StarEq => write!(f, "*="),
            Token::SlashEq => write!(f, "/="),
            Token::PercentEq => write!(f, "%="),
            Token::AndEq => write!(f, "&="),
            Token::OrEq => write!(f, "|="),
            Token::CaretEq => write!(f, "^="),
            Token::ShlEq => write!(f, "<<="),
            Token::ShrEq => write!(f, ">>="),
            Token::LParen => write!(f, "("),
            Token::RParen => write!(f, ")"),
            Token::LBrace => write!(f, "{{"),
            Token::RBrace => write!(f, "}}"),
            Token::LBracket => write!(f, "["),
            Token::RBracket => write!(f, "]"),
            Token::Comma => write!(f, ","),
            Token::Colon => write!(f, ":"),
            Token::Semi => write!(f, ";"),
            Token::Dot => write!(f, "."),
            Token::Ellipsis => write!(f, "..."),
            Token::DotDot => write!(f, ".."),
            Token::Arrow => write!(f, "->"),
            Token::FatArrow => write!(f, "=>"),
            Token::ColonColon => write!(f, "::"),
            Token::Eof => write!(f, "<EOF>"),
        }
    }
}

impl Token {
    /// Check if this token is a binary operator
    pub fn is_binary_op(&self) -> bool {
        matches!(
            self,
            Token::Plus
                | Token::Minus
                | Token::Star
                | Token::Slash
                | Token::Percent
                | Token::EqEq
                | Token::NotEq
                | Token::Lt
                | Token::LtEq
                | Token::Gt
                | Token::GtEq
                | Token::AndAnd
                | Token::OrOr
                | Token::And
                | Token::Or
                | Token::Caret
                | Token::Shl
                | Token::Shr
        )
    }

    /// Check if this token is a unary operator
    pub fn is_unary_op(&self) -> bool {
        matches!(self, Token::Not | Token::Minus | Token::Tilde)
    }
}
