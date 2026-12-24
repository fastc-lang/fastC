//! `fastc doc` and the MCP `stdlib` tool: the standard library's
//! signatures, contracts and capabilities (#143).
//!
//! The standard library is the prelude (`crate::prelude::PRELUDE_SRC`),
//! compiled into the binary, so an agent can't read it from disk. This
//! module lists it from the parsed prelude itself, so the listing can't
//! drift from what the compiler accepts: every public function of every
//! prelude module with its signature, `@requires` / `@ensures`, the
//! capabilities it takes and its doc comment, and the types the prelude
//! declares.
//!
//! A query is a module (`fs`), a function (`fs::read_bytes`), a type
//! (`Str`), or a bare name (`from_cstr`), which matches every public
//! function and type of that name. Without a query, the overview lists
//! every module and its function names.

use std::fmt::Write as _;

use crate::ast::{EnumDecl, FnDecl, Item, StructDecl};

/// One public prelude function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocFn {
    /// `fs::read_bytes`.
    pub path: String,
    /// `fs`.
    pub module: String,
    /// `read_bytes`.
    pub name: String,
    /// `fn read_bytes(cap: ref(CapFsRead), path: raw(u8)) -> opt(Vec[u8])`.
    pub signature: String,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    /// `Cap*` types it takes (`ref(CapFsRead)`), in parameter order.
    pub capabilities: Vec<String>,
    /// `unsafe fn`: callable only from an `unsafe` block.
    pub is_unsafe: bool,
    /// The doc comment, one entry per line.
    pub doc: Vec<String>,
}

/// One prelude type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocType {
    /// `Str`, or `regex::Regex` for a type declared in a module.
    pub path: String,
    /// `struct Str { ... }` as canonical source (field list only), or
    /// `enum FsError { Ok, NotFound, ... }`.
    pub definition: String,
    pub doc: Vec<String>,
    /// For an enum, each variant as code writes it (`FsError_NotFound`);
    /// empty for a struct.
    pub variants: Vec<String>,
}

/// One prelude module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocModule {
    /// `fs`, or `a::b` for a nested module.
    pub name: String,
    pub functions: Vec<DocFn>,
    pub types: Vec<DocType>,
}

/// The whole standard library, in prelude order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stdlib {
    pub modules: Vec<DocModule>,
    /// Types declared outside any module (`Str`, `Vec[T]`, `Caps`, ...).
    pub types: Vec<DocType>,
}

/// What a query matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found<'a> {
    /// No query: every module.
    Overview(&'a Stdlib),
    Module(&'a DocModule),
    /// Functions and types (a `mod::fn` path, a type, or a bare name that
    /// several modules define).
    Items(Vec<&'a DocFn>, Vec<&'a DocType>),
}

/// Parse the prelude and collect its public surface.
pub fn stdlib() -> Stdlib {
    let items = crate::prelude::prelude_items();
    let mut out = Stdlib {
        modules: Vec::new(),
        types: Vec::new(),
    };
    for item in &items {
        match item {
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    collect_module(&m.name, body, &mut out.modules);
                }
            }
            Item::Struct(s) => out.types.push(doc_type(None, s)),
            Item::Enum(e) => out.types.push(doc_enum(None, e)),
            _ => {}
        }
    }
    out
}

fn collect_module(name: &str, body: &[Item], out: &mut Vec<DocModule>) {
    let mut module = DocModule {
        name: name.to_string(),
        functions: Vec::new(),
        types: Vec::new(),
    };
    let mut nested = Vec::new();
    for item in body {
        match item {
            Item::Fn(f) if f.is_pub => module.functions.push(doc_fn(name, f)),
            Item::Struct(s) if declared_pub(s.span.start, "pub struct ") => {
                module.types.push(doc_type(Some(name), s))
            }
            Item::Enum(e) if declared_pub(e.span.start, "pub enum ") => {
                module.types.push(doc_enum(Some(name), e))
            }
            Item::Mod(m) => {
                if let Some(b) = &m.body {
                    nested.push((format!("{}::{}", name, m.name), b));
                }
            }
            _ => {}
        }
    }
    out.push(module);
    for (n, b) in nested {
        collect_module(&n, b, out);
    }
}

/// Is a struct or enum in a prelude module declared `pub` (`keyword` is
/// `"pub struct "` or `"pub enum "`)? The AST does not record it for
/// types, so read the declaration's line.
fn declared_pub(span_start: usize, keyword: &str) -> bool {
    let src = crate::prelude::PRELUDE_SRC;
    let Some(start) = span_start
        .checked_sub(crate::diag::files::PRELUDE_BASE)
        .filter(|i| *i <= src.len())
    else {
        return false;
    };
    let line_start = src[..start].rfind('\n').map_or(0, |i| i + 1);
    src[line_start..].trim_start().starts_with(keyword)
}

fn doc_fn(module: &str, f: &FnDecl) -> DocFn {
    let mut signature = crate::review::signature(f);
    if f.is_unsafe {
        signature = format!("unsafe {}", signature);
    }
    let mut capabilities = Vec::new();
    for p in &f.params {
        if let Some(c) = crate::caps_summary::cap_name_in(&p.ty)
            && !capabilities.contains(&c)
        {
            capabilities.push(c);
        }
    }
    DocFn {
        path: format!("{}::{}", module, f.name),
        module: module.to_string(),
        name: f.name.clone(),
        signature,
        requires: f.requires.iter().map(crate::fmt::expr_to_source).collect(),
        ensures: f.ensures.iter().map(crate::fmt::expr_to_source).collect(),
        capabilities,
        is_unsafe: f.is_unsafe,
        doc: f.doc_comments.clone(),
    }
}

fn doc_type(module: Option<&str>, s: &StructDecl) -> DocType {
    let generics = if s.generics.is_empty() {
        String::new()
    } else {
        let g: Vec<&str> = s.generics.iter().map(|t| t.name.as_str()).collect();
        format!("[{}]", g.join(", "))
    };
    let fields: Vec<String> = s
        .fields
        .iter()
        .map(|f| format!("{}: {}", f.name, crate::fmt::type_to_source(&f.ty)))
        .collect();
    let definition = if fields.is_empty() {
        format!("struct {}{} {{}}", s.name, generics)
    } else {
        format!("struct {}{} {{ {} }}", s.name, generics, fields.join(", "))
    };
    DocType {
        path: match module {
            Some(m) => format!("{}::{}", m, s.name),
            None => s.name.clone(),
        },
        definition,
        doc: s.doc_comments.clone(),
        variants: Vec::new(),
    }
}

fn doc_enum(module: Option<&str>, e: &EnumDecl) -> DocType {
    // A variant with data shows its payload types (RFC 0011).
    let names: Vec<String> = e
        .variants
        .iter()
        .map(|v| match &v.fields {
            Some(f) => format!(
                "{}({})",
                v.name,
                f.iter()
                    .map(|t| t.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            None => v.name.clone(),
        })
        .collect();
    let variants: Vec<String> = e
        .variants
        .iter()
        .map(|v| format!("{}_{}", e.name, v.name))
        .collect();
    let mut doc = e.doc_comments.clone();
    if !doc.is_empty() {
        doc.push(String::new());
    }
    if e.variants.iter().any(|v| v.fields.is_some()) {
        doc.push(format!(
            "Variants are written `{}`: build one with `{}(...)`, inspect it with `match` or \
             `is(e, {})`.",
            variants.join("`, `"),
            variants[e
                .variants
                .iter()
                .position(|v| v.fields.is_some())
                .unwrap_or(0)],
            variants[0]
        ));
    } else {
        doc.push(format!(
            "Variants are written `{}` (compare with `==`).",
            variants.join("`, `")
        ));
    }
    DocType {
        path: match module {
            Some(m) => format!("{}::{}", m, e.name),
            None => e.name.clone(),
        },
        definition: format!("enum {} {{ {} }}", e.name, names.join(", ")),
        doc,
        variants,
    }
}

impl Stdlib {
    /// Look `query` up (see the module docs). `None` is the overview.
    /// `Err` carries a message with close matches.
    pub fn find(&self, query: Option<&str>) -> Result<Found<'_>, String> {
        let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) else {
            return Ok(Found::Overview(self));
        };
        if let Some(m) = self.modules.iter().find(|m| m.name == q) {
            return Ok(Found::Module(m));
        }
        let fns: Vec<&DocFn> = self.functions().filter(|f| f.path == q).collect();
        let types: Vec<&DocType> = self.all_types().filter(|t| t.path == q).collect();
        if !fns.is_empty() || !types.is_empty() {
            return Ok(Found::Items(fns, types));
        }
        // A bare name: every function or type of that name.
        let fns: Vec<&DocFn> = self.functions().filter(|f| f.name == q).collect();
        let types: Vec<&DocType> = self
            .all_types()
            .filter(|t| base_name(&t.path) == q)
            .collect();
        if !fns.is_empty() || !types.is_empty() {
            return Ok(Found::Items(fns, types));
        }
        // A variant as code writes it (`FsError_NotFound`): its enum.
        let types: Vec<&DocType> = self
            .all_types()
            .filter(|t| t.variants.iter().any(|v| v == q))
            .collect();
        if !types.is_empty() {
            return Ok(Found::Items(Vec::new(), types));
        }
        if let Some((_, what)) = BUILTINS.iter().find(|(name, _)| *name == q) {
            return Err(format!(
                "`{}` is a language builtin, not a standard library function: {}",
                q, what
            ));
        }
        if let Some((_, what)) = CONCEPTS.iter().find(|(names, _)| names.contains(&q)) {
            return Err(format!("no standard library item named `{q}`: {what}"));
        }
        let needle = base_name(q).to_ascii_lowercase();
        let mut close: Vec<&str> = self
            .functions()
            .map(|f| f.path.as_str())
            .chain(self.all_types().map(|t| t.path.as_str()))
            .chain(self.modules.iter().map(|m| m.name.as_str()))
            .filter(|p| p.to_ascii_lowercase().contains(&needle))
            .collect();
        close.truncate(12);
        let hint = if close.is_empty() {
            "run `fastc doc` (or the MCP `stdlib` tool without a query) to list every module"
                .to_string()
        } else {
            format!("did you mean: {}", close.join(", "))
        };
        Err(format!(
            "no standard library module, function or type named `{}`; {}",
            q, hint
        ))
    }

    fn functions(&self) -> impl Iterator<Item = &DocFn> {
        self.modules.iter().flat_map(|m| m.functions.iter())
    }

    fn all_types(&self) -> impl Iterator<Item = &DocType> {
        self.types
            .iter()
            .chain(self.modules.iter().flat_map(|m| m.types.iter()))
    }
}

fn base_name(path: &str) -> &str {
    let name = path.rsplit("::").next().unwrap_or(path);
    name.split('[').next().unwrap_or(name)
}

/// Names agents looked up that fastC spells differently, with the answer
/// (from the transcripts of benchmarks/agent-tasks-hard, #281).
const CONCEPTS: &[(&[&str], &str)] = &[
    (
        &[
            "wrapping",
            "wrapping_add",
            "wrapping_mul",
            "wrapping_sub",
            "overflow",
        ],
        "unsigned arithmetic (`u8` .. `u64`, `usize`) wraps; signed arithmetic traps on \
         overflow (and must be proven not to at V3). For a checked result use \
         `math::checked_add_u64`, `checked_mul_u64`, `checked_add_i64`, `checked_mul_i64` \
         (each returns an `opt`)",
    ),
    (
        &["checked_mul", "checked_add", "checked_sub"],
        "`math::checked_add_u64`, `math::checked_mul_u64`, `math::checked_add_i64` and \
         `math::checked_mul_i64` return `none` when the result doesn't fit",
    ),
    (
        &["file", "open", "fopen", "File", "close"],
        "files are read and written whole, with a capability: `fs::read_bytes(fs_read, \
         addr(path))`, `fs::write_bytes(fs_write, addr(path), addr(data))`, `fs::rename`, \
         `fs::remove_file` (`fastc doc fs`); there are no file handles",
    ),
    (
        &[
            "as_slice",
            "slice",
            "as_bytes",
            "str::as_bytes",
            "vec::as_slice",
        ],
        "a `Vec` has no slice view: read it with `vec::get(addr(v), i)` and \
         `vec::len(addr(v))`; `vec::from_slice(s)` copies a slice (such as `bytes(\"..\")`) \
         into a new `Vec`",
    ),
    (
        &[
            "i64",
            "u64",
            "usize",
            "i32",
            "u32",
            "u64_max",
            "i64_max",
            "usize_max",
            "MAX",
            "max_value",
        ],
        "there are no `MAX` constants: write the literal (`9223372036854775807` for `i64`, \
         `18446744073709551615` for `u64`), with `cast(T, ..)` where the type isn't clear; \
         every `Vec` length is at most `isize::MAX`",
    ),
    (
        &["vec::from_array", "vec::of", "vec!"],
        "build a vec with `vec::new(seed)` and `vec::push(addrm(v), x)`, or copy a slice with \
         `vec::from_slice(s)`",
    ),
];

/// Builtins for `opt` / `res` that are syntax, not prelude functions, so a
/// lookup of one says what it is instead of "no such function" (#137).
const BUILTINS: &[(&str, &str)] = &[
    ("some", "`some(x)` builds an `opt(T)` holding `x`"),
    ("none", "`none(T)` is the empty `opt(T)`"),
    (
        "ok",
        "`ok(x)` builds a `res(T, E)`; `E` comes from the expected type",
    ),
    (
        "err",
        "`err(e)` builds a `res(T, E)`; `T` comes from the expected type",
    ),
    ("is_some", "`is_some(o)`: bool, `o: opt(T)` holds a value"),
    ("is_none", "`is_none(o)`: bool, `o: opt(T)` is empty"),
    ("is_ok", "`is_ok(r)`: bool, `r: res(T, E)` is `ok`"),
    ("is_err", "`is_err(r)`: bool, `r: res(T, E)` is `err`"),
    (
        "unwrap_or",
        "`unwrap_or(x, d)`: the value inside `x` (an `opt` or `res`), or `d`",
    ),
    (
        "unwrap_checked",
        "`if let v = unwrap_checked(o) { }` is the 1.0 form of `if let some(v) = o { }`",
    ),
    (
        "match",
        "`match e { E_V(x, _) => { } E_W => { } }`: an exhaustive match on an enum, \
         `opt` (`some(x)` / `none`) or `res` (`ok(v)` / `err(e)`); since 1.6",
    ),
    (
        "is",
        "`is(e, E_V)`: bool, the enum value `e` holds variant `E_V`; since 1.6",
    ),
    (
        "is_nan",
        "`is_nan(x)`: bool, the float `x` is a NaN (RFC 0020; usable in contracts)",
    ),
    (
        "is_finite",
        "`is_finite(x)`: bool, the float `x` is neither an infinity nor a NaN (RFC 0020)",
    ),
    (
        "signbit",
        "`signbit(x)`: bool, the sign bit of the float `x` (true for `-0.0`; RFC 0020)",
    ),
    (
        "bit_cast",
        "`bit_cast(T, x)`: the bits of `x` as `T`, between `f64` / `f64ieee` and `u64`, \
         and `f32` / `f32ieee` and `u32` (RFC 0020)",
    ),
];

const BUILTIN_NOTE: &str = "Builtins for `opt` / `res` (syntax, not in any module): \
`some(x)`, `none(T)`, `ok(x)`, `err(e)`, `is_some`, `is_none`, `is_ok`, `is_err`, \
`unwrap_or(x, d)`, and `if let some(v) = o { }` / `if let ok(v) = r { } else err(e) { }`. \
Since 1.6, `match` on an enum, `opt` or `res` (exhaustive), enum variants with data \
(`E_V(x)`), `if let E_V(x) = e { }` and `is(e, E_V)`. \
Float builtins (RFC 0020): `is_nan(x)`, `is_finite(x)`, `signbit(x)`, `bit_cast(T, x)`.";

const USAGE: &str = "Call a function as `module::name(...)`, or import it with \
`use module::name;` at the top of the file. A function that takes a `ref(Cap*)` \
parameter needs that capability: `main` gets them from `caps::init()` and passes \
them down. A `@requires` is the caller's obligation (`fastc prove` checks it at \
each call site); an `@ensures` is what you may rely on.";

/// Markdown rendering of a lookup.
pub fn to_markdown(found: &Found<'_>) -> String {
    let mut s = String::new();
    match found {
        Found::Overview(lib) => {
            let _ = writeln!(s, "# fastC standard library\n");
            let _ = writeln!(
                s,
                "Look up a module with `fastc doc <module>`, a function with \
                 `fastc doc <module>::<fn>`, or a bare name with `fastc doc <name>` \
                 (MCP: the `stdlib` tool's `query`). {}\n",
                USAGE
            );
            let _ = writeln!(s, "| module | capabilities used by functions | functions |");
            let _ = writeln!(s, "|---|---|---|");
            for m in &lib.modules {
                let mut caps: Vec<&str> = m
                    .functions
                    .iter()
                    .flat_map(|f| f.capabilities.iter().map(String::as_str))
                    .collect();
                caps.sort();
                caps.dedup();
                let names: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
                let _ = writeln!(
                    s,
                    "| `{}` | {} | {} |",
                    m.name,
                    if caps.is_empty() {
                        "none".to_string()
                    } else {
                        caps.iter()
                            .map(|cap| {
                                let mut users = m
                                    .functions
                                    .iter()
                                    .filter(|f| f.capabilities.iter().any(|c| c == *cap));
                                match (users.next(), users.next()) {
                                    (Some(f), None) if m.functions.len() > 1 => {
                                        format!("{cap} (`{}` only)", f.name)
                                    }
                                    _ => cap.to_string(),
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    },
                    names.join(", ")
                );
            }
            let types: Vec<String> = lib
                .types
                .iter()
                .chain(lib.modules.iter().flat_map(|m| m.types.iter()))
                .map(|t| format!("`{}`", t.path))
                .collect();
            let _ = writeln!(s, "\nTypes: {}", types.join(", "));
            let _ = writeln!(s, "\n{}", BUILTIN_NOTE);
        }
        // One line per function (#98's transcripts: agents ran `fastc doc
        // vec` to find a name, and its 14 KB of full entries was the
        // largest tool output of a run). `fastc doc vec::get` has the rest.
        Found::Module(m) => {
            let _ = writeln!(s, "# Module `{}`\n", m.name);
            let _ = writeln!(
                s,
                "Call as `{}::name(...)`. `fastc doc {}::<name>` shows one function in full \
                 (its documentation, `@requires` and `@ensures`); `--json` gives everything.\n",
                m.name, m.name
            );
            for t in &m.types {
                let _ = writeln!(s, "- type `{}`{}", t.path, summary(&t.doc));
            }
            for f in &m.functions {
                write_fn_line(&mut s, f);
            }
        }
        Found::Items(fns, types) => {
            for t in types {
                write_type(&mut s, t);
            }
            for f in fns {
                write_fn(&mut s, f);
            }
        }
    }
    s
}

/// ` -- ` and the first sentence of a doc comment, or nothing.
fn summary(doc: &[String]) -> String {
    let text = doc.join(" ");
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    // The first sentence: up to a period followed by a space (not one
    // inside a backtick span, like `vec::len(v).`).
    let mut in_code = false;
    let mut end = text.len();
    for (i, c) in text.char_indices() {
        match c {
            '`' => in_code = !in_code,
            '.' if !in_code && text[i + 1..].starts_with(' ') => {
                end = i + 1;
                break;
            }
            _ => {}
        }
    }
    format!(" -- {}", &text[..end])
}

/// One line: the signature, its `@requires` (the caller's obligation),
/// and the first sentence of the documentation.
fn write_fn_line(s: &mut String, f: &DocFn) {
    let sig = f.signature.strip_prefix("fn ").unwrap_or(&f.signature);
    let requires: String = f
        .requires
        .iter()
        .map(|c| format!(" `@requires({})`", c))
        .collect();
    let unsafe_note = if f.is_unsafe { " (unsafe)" } else { "" };
    let _ = writeln!(
        s,
        "- `{}::{}`{}{}{}",
        f.module,
        sig,
        requires,
        unsafe_note,
        summary(&f.doc)
    );
}

fn write_fn(s: &mut String, f: &DocFn) {
    let _ = writeln!(s, "## `{}`\n", f.path);
    let _ = writeln!(s, "```fastc\n{}\n```\n", f.signature);
    let caps = if f.capabilities.is_empty() {
        "none".to_string()
    } else {
        f.capabilities
            .iter()
            .map(|c| format!("`{}`", c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(s, "- Capabilities: {}", caps);
    let clauses = |attr: &str, cs: &[String]| {
        if cs.is_empty() {
            "none".to_string()
        } else {
            cs.iter()
                .map(|c| format!("`@{}({})`", attr, c))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let _ = writeln!(s, "- Requires: {}", clauses("requires", &f.requires));
    let _ = writeln!(s, "- Ensures: {}", clauses("ensures", &f.ensures));
    if f.is_unsafe {
        let _ = writeln!(s, "- Unsafe: call it inside an `unsafe` block");
    }
    if !f.doc.is_empty() {
        let _ = writeln!(s, "\n{}", f.doc.join("\n").trim_end());
    }
    s.push('\n');
}

fn write_type(s: &mut String, t: &DocType) {
    let _ = writeln!(s, "## type `{}`\n", t.path);
    let _ = writeln!(s, "```fastc\n{}\n```\n", t.definition);
    if !t.doc.is_empty() {
        let _ = writeln!(s, "{}\n", t.doc.join("\n").trim_end());
    }
}

fn fn_json(f: &DocFn) -> serde_json::Value {
    serde_json::json!({
        "path": f.path,
        "module": f.module,
        "name": f.name,
        "signature": f.signature,
        "requires": f.requires,
        "ensures": f.ensures,
        "capabilities": f.capabilities,
        "unsafe": f.is_unsafe,
        "doc": f.doc.join("\n"),
    })
}

fn type_json(t: &DocType) -> serde_json::Value {
    serde_json::json!({
        "path": t.path,
        "definition": t.definition,
        "doc": t.doc.join("\n"),
        "variants": t.variants,
    })
}

/// JSON rendering of a lookup (schema `fastc.doc.v1`): `modules` (the
/// overview and a module lookup), `functions` and `types`.
pub fn to_json(found: &Found<'_>) -> serde_json::Value {
    let module_json = |m: &DocModule| {
        serde_json::json!({
            "name": m.name,
            "functions": m.functions.iter().map(fn_json).collect::<Vec<_>>(),
            "types": m.types.iter().map(type_json).collect::<Vec<_>>(),
        })
    };
    match found {
        Found::Overview(lib) => serde_json::json!({
            "schema": "fastc.doc.v1",
            "modules": lib.modules.iter().map(module_json).collect::<Vec<_>>(),
            "types": lib.types.iter().map(type_json).collect::<Vec<_>>(),
        }),
        Found::Module(m) => serde_json::json!({
            "schema": "fastc.doc.v1",
            "modules": [module_json(m)],
        }),
        Found::Items(fns, types) => serde_json::json!({
            "schema": "fastc.doc.v1",
            "functions": fns.iter().map(|f| fn_json(f)).collect::<Vec<_>>(),
            "types": types.iter().map(|t| type_json(t)).collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_public_functions_with_capabilities() {
        let lib = stdlib();
        let Found::Items(fns, _) = lib.find(Some("fs::read_bytes")).unwrap() else {
            panic!("expected items");
        };
        assert_eq!(fns.len(), 1);
        assert!(fns[0].signature.starts_with("fn read_bytes("));
        assert_eq!(fns[0].capabilities, vec!["CapFsRead".to_string()]);
        // Private helpers and types stay out.
        assert!(lib.find(Some("fs::rawm_null")).is_err());
        assert!(lib.find(Some("regex::Vm")).is_err());
        assert!(lib.find(Some("regex::Regex")).is_ok());
    }

    #[test]
    fn overview_scopes_capabilities_and_lookups_explain_runtime_checks() {
        let lib = stdlib();
        let doc = |query| to_markdown(&lib.find(query).unwrap());
        assert!(doc(None).contains("| `hashmap` | CapRand (`random_map` only) |"));
        assert!(doc(Some("hashmap::new_map")).contains("Capabilities: none"));
        assert!(doc(Some("cli::arg_at")).contains("cli::is_null"));
        assert!(doc(Some("str::byte_at")).contains("vector access traps"));
    }

    #[test]
    fn a_module_is_one_line_per_function() {
        let lib = stdlib();
        let md = to_markdown(&lib.find(Some("vec")).unwrap());
        // The signature, the caller's `@requires` and the first sentence,
        // on one line; the rest is one `fastc doc vec::get` away.
        let get = md
            .lines()
            .find(|l| l.starts_with("- `vec::get[T]("))
            .expect("vec::get listed");
        assert!(get.contains("`@requires(i < (deref(v)).len)`"), "{get}");
        assert!(get.contains("-- Read the element at index `i`"), "{get}");
        assert!(!md.contains("- Capabilities:"), "{md}");
        assert!(md.contains("`fastc doc vec::<name>`"), "{md}");
        let fns = match lib.find(Some("vec")).unwrap() {
            Found::Module(m) => m.functions.len(),
            _ => panic!("expected a module"),
        };
        assert_eq!(
            md.lines().filter(|l| l.starts_with("- `vec::")).count(),
            fns
        );
        // Well under half the full entries.
        let full: usize = match lib.find(Some("vec")).unwrap() {
            Found::Module(m) => m
                .functions
                .iter()
                .map(|f| {
                    let mut s = String::new();
                    write_fn(&mut s, f);
                    s.len()
                })
                .sum(),
            _ => 0,
        };
        assert!(md.len() * 2 < full, "{} vs {}", md.len(), full);
        // The first sentence ends at a period outside backticks.
        assert_eq!(
            summary(&["Ends `a.b` here. Not this.".into()]),
            " -- Ends `a.b` here."
        );
        assert_eq!(summary(&[]), "");
    }

    #[test]
    fn names_agents_guessed_get_an_answer() {
        let lib = stdlib();
        for q in ["wrapping", "checked_mul", "file", "as_slice", "u64_max"] {
            let err = lib.find(Some(q)).unwrap_err();
            assert!(
                err.contains(&format!("no standard library item named `{q}`")),
                "{err}"
            );
        }
        // The functions those answers name exist.
        for path in [
            "math::checked_add_u64",
            "math::checked_mul_u64",
            "math::checked_add_i64",
            "math::checked_mul_i64",
            "vec::from_slice",
            "vec::dispose",
        ] {
            assert!(lib.find(Some(path)).is_ok(), "{path}");
        }
    }

    #[test]
    fn bare_names_search_every_module() {
        let lib = stdlib();
        let Found::Items(fns, _) = lib.find(Some("from_cstr")).unwrap() else {
            panic!("expected items");
        };
        assert!(fns.iter().any(|f| f.path == "str::from_cstr"));
        let Found::Items(_, types) = lib.find(Some("Str")).unwrap() else {
            panic!("expected items");
        };
        assert_eq!(types.len(), 1);
    }

    #[test]
    fn unknown_names_suggest_close_matches() {
        let err = stdlib().find(Some("io::print_i6")).unwrap_err();
        assert!(err.contains("io::print_i64"), "{err}");
    }

    #[test]
    fn res_variants_and_builtins_are_described() {
        let lib = stdlib();
        for path in [
            "fs::read_bytes_res",
            "fs::read_to_str_res",
            "fs::stat_res",
            "fs::list_dir_res",
            "proc::run_res",
            "proc::output_res",
        ] {
            let Found::Items(fns, _) = lib.find(Some(path)).unwrap() else {
                panic!("expected items for {path}");
            };
            assert!(fns[0].signature.contains("-> res("), "{path}");
        }
        for b in ["is_ok", "is_some", "unwrap_or", "ok"] {
            let err = lib.find(Some(b)).unwrap_err();
            assert!(err.contains("is a language builtin"), "{err}");
        }
        assert!(to_markdown(&lib.find(None).unwrap()).contains("`unwrap_or(x, d)`"));
    }

    #[test]
    fn contracts_are_listed() {
        let lib = stdlib();
        let with_contract = lib
            .modules
            .iter()
            .flat_map(|m| m.functions.iter())
            .find(|f| !f.ensures.is_empty() || !f.requires.is_empty());
        assert!(
            with_contract.is_some(),
            "some prelude function has a contract"
        );
    }

    #[test]
    fn enums_are_listed_with_their_variant_spellings() {
        let lib = stdlib();
        let Ok(Found::Items(_, types)) = lib.find(Some("ParseIntError")) else {
            panic!("ParseIntError not found");
        };
        assert_eq!(
            types[0].definition,
            "enum ParseIntError { Empty, InvalidDigit, Overflow }"
        );
        assert!(
            types[0]
                .variants
                .contains(&"ParseIntError_Overflow".to_string())
        );
        // A variant as code writes it finds its enum.
        let Ok(Found::Items(fns, types)) = lib.find(Some("FsError_NotFound")) else {
            panic!("FsError_NotFound not found");
        };
        assert!(fns.is_empty());
        assert_eq!(types[0].path, "FsError");
        let overview = to_markdown(&Found::Overview(&lib));
        for name in ["`FsError`", "`ProcError`", "`NetError`", "`ParseIntError`"] {
            assert!(overview.contains(name), "overview lacks {name}");
        }
    }
}
