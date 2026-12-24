//! Embedded data tables (#319, RFC 0026).
//!
//! A program includes binary data at compile time with a constant whose
//! initializer is `embed("name")`:
//!
//! ```text
//! // fastc.toml
//! [embed]
//! psl = "data/psl.bin"
//! widths = { path = "data/widths.bin", max_bytes = 33554432 }
//!
//! // src/main.fc
//! const PSL: slice(u8) = embed("psl");
//! const WIDTHS: slice(Width) = embed("widths");   // struct Width { lo: u32, hi: u32, w: u8 }
//! ```
//!
//! The file must be declared in `fastc.toml` (a source file can't name an
//! arbitrary path), live inside the project, and fit its size limit
//! ([`DEFAULT_MAX_BYTES`], at most [`HARD_MAX_BYTES`]). Its SHA-256 is
//! recorded in `fastc.lock` like a dependency's content hash: a build
//! whose file no longer has the recorded hash fails (tamper detection)
//! until `fastc lock --force` accepts the change, so new data shows up in
//! review as a `fastc.lock` change. `fastc sbom` lists every embedded
//! file with its hash.
//!
//! The constant is a `slice(T)` whose length is known to the verifier, so
//! `at(PSL, i)` under `i < PSL.len` is a proven access. `T` is an integer
//! type (`u8` .. `i64`, not `usize` / `isize`, whose width varies) or a
//! struct of such fields: the file holds the elements one after the other,
//! each field little-endian, in declaration order, with no padding. The
//! compiler decodes them and emits a C array with an initializer, the same
//! bytes on every target; nothing runs at build time.

use std::path::{Component, Path};
use std::sync::Arc;

use crate::ast::{ConstExpr, EmbedData, File, Item, PrimitiveType, TypeExpr};
use crate::deps::{EmbedSpec, LockedEmbed, Lockfile, Manifest};
use crate::diag::CompileError;

/// The size limit of an `[embed]` entry without `max_bytes`: 16 MiB.
pub const DEFAULT_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The largest `max_bytes` may be: 256 MiB.
pub const HARD_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// One integer field of an element: its width in bytes and signedness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scalar {
    pub bytes: usize,
    pub signed: bool,
}

impl Scalar {
    /// The integer types an element may hold: fixed-width only.
    pub fn of(p: PrimitiveType) -> Option<Scalar> {
        use PrimitiveType as P;
        let (bytes, signed) = match p {
            P::U8 => (1, false),
            P::I8 => (1, true),
            P::U16 => (2, false),
            P::I16 => (2, true),
            P::U32 => (4, false),
            P::I32 => (4, true),
            P::U64 => (8, false),
            P::I64 => (8, true),
            _ => return None,
        };
        Some(Scalar { bytes, signed })
    }

    /// The value of the little-endian scalar `raw` (exactly `self.bytes`
    /// long) as a C constant of its type, valid in C11 with `<stdint.h>`.
    pub fn c_literal(self, raw: &[u8]) -> String {
        let mut u: u64 = 0;
        for (i, b) in raw.iter().enumerate() {
            u |= u64::from(*b) << (8 * i);
        }
        let bits = 8 * self.bytes as u32;
        if self.signed {
            // Sign-extend from the field's width.
            let v = ((u << (64 - bits)) as i64) >> (64 - bits);
            match self.bytes {
                8 if v == i64::MIN => "(-INT64_C(9223372036854775807) - 1)".to_string(),
                8 => format!("INT64_C({})", v),
                4 if v == i64::from(i32::MIN) => "(-2147483647 - 1)".to_string(),
                _ => v.to_string(),
            }
        } else {
            match self.bytes {
                8 => format!("UINT64_C({})", u),
                4 => format!("{}u", u),
                _ => u.to_string(),
            }
        }
    }
}

/// The fields of an element of type `elem`, given a way to look a struct
/// up by name (its field types, `None` for an unknown or generic struct),
/// or why `elem` can't be an element.
pub fn element_layout(
    elem: &TypeExpr,
    structs: &dyn Fn(&str) -> Option<Vec<TypeExpr>>,
) -> Result<Vec<Scalar>, String> {
    const WHY: &str = "an embedded table's elements are fixed-width integers (`u8` .. `i64`) \
                       or structs of them";
    match elem {
        TypeExpr::Primitive(p) => Scalar::of(*p).map(|s| vec![s]).ok_or_else(|| match p {
            PrimitiveType::Usize | PrimitiveType::Isize => format!(
                "`{}` has a different width on different targets; {} (use `u32` or `u64`)",
                p, WHY
            ),
            _ => format!("`{}` can't be an element: {}", p, WHY),
        }),
        TypeExpr::Named(name) => {
            let fields =
                structs(name).ok_or_else(|| format!("`{}` can't be an element: {}", name, WHY))?;
            if fields.is_empty() {
                return Err(format!("struct `{}` has no fields: {}", name, WHY));
            }
            fields
                .iter()
                .map(|t| match t {
                    TypeExpr::Primitive(p) => Scalar::of(*p),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| {
                    format!(
                        "struct `{}` has a field that is not a fixed-width integer: {}",
                        name, WHY
                    )
                })
        }
        other => Err(format!("`{}` can't be an element: {}", other, WHY)),
    }
}

/// The size in bytes of one element with fields `layout`.
pub fn element_size(layout: &[Scalar]) -> usize {
    layout.iter().map(|s| s.bytes).sum()
}

/// The element size of a `slice(elem)` constant, looking structs up in
/// `items` (canonical names, `m::S` inside module `m`).
pub fn element_size_in(elem: &TypeExpr, items: &[Item]) -> Option<usize> {
    let lookup = |name: &str| struct_fields(items, name);
    element_layout(elem, &lookup).ok().map(|l| element_size(&l))
}

/// The field types of the non-generic struct `name` (`m::S` for one in
/// module `m`) declared in `items`.
pub fn struct_fields(items: &[Item], name: &str) -> Option<Vec<TypeExpr>> {
    let mut parts: Vec<&str> = name.split("::").collect();
    let last = parts.pop()?;
    let mut scope = items;
    for m in parts {
        scope = scope.iter().find_map(|i| match i {
            Item::Mod(md) if md.name == m => md.body.as_deref(),
            _ => None,
        })?;
    }
    scope.iter().find_map(|i| match i {
        Item::Struct(s) if s.name == last && s.generics.is_empty() => {
            Some(s.fields.iter().map(|f| f.ty.clone()).collect())
        }
        _ => None,
    })
}

/// Does `file` have an `embed(...)` constant?
pub fn uses_embed(file: &File) -> bool {
    fn walk(items: &[Item]) -> bool {
        items.iter().any(|i| match i {
            Item::Const(c) => matches!(c.value, ConstExpr::Embed(_)),
            Item::Mod(m) => m.body.as_deref().is_some_and(walk),
            _ => false,
        })
    }
    walk(&file.items)
}

/// SHA-256 of `bytes`, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    crate::db::sha256(bytes)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

/// Is `name` usable as an `[embed]` key?
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Read the `[embed]` entry `name` of the project at `root`: check its
/// name, that its path stays inside the project, and its size limit, then
/// hash it. Returns the lock entry and the contents.
pub fn load_entry(
    root: &Path,
    name: &str,
    spec: &EmbedSpec,
) -> Result<(LockedEmbed, Arc<[u8]>), String> {
    // A project found from a relative path has the root "".
    let root = if root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        root
    };
    if !valid_name(name) {
        return Err(format!(
            "`{}` is not a valid [embed] name: use letters, digits, `_` and `-`",
            name
        ));
    }
    let max = spec.max_bytes();
    if max > HARD_MAX_BYTES {
        return Err(format!(
            "[embed] {}: max_bytes = {} is above the limit of {} bytes (256 MiB)",
            name, max, HARD_MAX_BYTES
        ));
    }
    let written = spec.path();
    let rel = Path::new(written);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "[embed] {}: `{}` must be a path inside the project, relative to fastc.toml, \
             without `..`",
            name, written
        ));
    }
    let path = root.join(rel);
    // A symbolic link must not lead out of the project either.
    let (Ok(canon_root), Ok(canon)) = (root.canonicalize(), path.canonicalize()) else {
        return Err(format!(
            "[embed] {}: can't read `{}`: no such file",
            name, written
        ));
    };
    if !canon.starts_with(&canon_root) {
        return Err(format!(
            "[embed] {}: `{}` leads outside the project",
            name, written
        ));
    }
    let meta = std::fs::metadata(&canon)
        .map_err(|e| format!("[embed] {}: can't read `{}`: {}", name, written, e))?;
    if !meta.is_file() {
        return Err(format!("[embed] {}: `{}` is not a file", name, written));
    }
    if meta.len() > max {
        return Err(format!(
            "[embed] {}: `{}` is {} bytes, more than its limit of {} bytes (raise it with \
             `{} = {{ path = \"{}\", max_bytes = N }}`, at most 256 MiB)",
            name,
            written,
            meta.len(),
            max,
            name,
            written
        ));
    }
    let bytes = std::fs::read(&canon)
        .map_err(|e| format!("[embed] {}: can't read `{}`: {}", name, written, e))?;
    if bytes.len() as u64 > max {
        return Err(format!(
            "[embed] {}: `{}` grew past its limit of {} bytes while it was read",
            name, written, max
        ));
    }
    let entry = LockedEmbed {
        name: name.to_string(),
        path: rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/"),
        size: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
    };
    Ok((entry, Arc::from(bytes)))
}

/// Check `entry` against what `lock` records for its name: a different
/// hash is a change nobody accepted yet.
pub fn check_lock(lock: &Lockfile, entry: &LockedEmbed) -> Result<(), String> {
    match lock.get_embed(&entry.name) {
        Some(locked) if !locked.sha256.eq_ignore_ascii_case(&entry.sha256) => Err(format!(
            "embedded data `{}` ({}) changed: its sha256 is {}, fastc.lock records {}",
            entry.name,
            entry.path,
            short(&entry.sha256),
            short(&locked.sha256)
        )),
        _ => Ok(()),
    }
}

/// The hint of a [`check_lock`] failure.
pub const CHANGED_HINT: &str = "the data is not what was reviewed. Check the new file, then \
     accept it with `fastc lock --force`: the change to fastc.lock is what review sees";

fn short(h: &str) -> String {
    h.chars().take(16).collect()
}

/// The project's `fastc.lock`, or an empty one.
pub fn read_lock(root: &Path) -> Result<Lockfile, String> {
    let path = root.join("fastc.lock");
    if path.exists() {
        Lockfile::load(&path).map_err(|e| e.to_string())
    } else {
        Ok(Lockfile::new())
    }
}

/// Every `[embed]` entry of the project at `root`, loaded and checked,
/// sorted by name. For `fastc lock`, `fastc build` and `fastc sbom`.
pub fn load_all(root: &Path, manifest: &Manifest) -> Result<Vec<LockedEmbed>, String> {
    manifest
        .embed
        .iter()
        .map(|(name, spec)| load_entry(root, name, spec).map(|(e, _)| e))
        .collect()
}

/// Fill the data of every `embed("name")` constant of `file`, which was
/// loaded from inside the project at `root` (or outside any project). An
/// error points at the constant. `source` is the entry file's text.
pub fn resolve(file: &mut File, root: Option<&Path>, source: &str) -> Result<(), CompileError> {
    if !uses_embed(file) {
        return Ok(());
    }
    let mut ctx = Resolve {
        root,
        source,
        manifest: None,
        lock: None,
        loaded: std::collections::HashMap::new(),
        errors: Vec::new(),
    };
    ctx.items(&mut file.items);
    match ctx.errors.len() {
        0 => Ok(()),
        1 => Err(ctx.errors.remove(0)),
        _ => Err(CompileError::multiple(ctx.errors)),
    }
}

struct Resolve<'a> {
    root: Option<&'a Path>,
    source: &'a str,
    manifest: Option<Result<Manifest, String>>,
    lock: Option<Result<Lockfile, String>>,
    loaded: std::collections::HashMap<String, EmbedData>,
    errors: Vec<CompileError>,
}

impl Resolve<'_> {
    fn items(&mut self, items: &mut [Item]) {
        for item in items {
            match item {
                Item::Const(c) => {
                    if let ConstExpr::Embed(e) = &mut c.value {
                        match self.load(&e.name) {
                            Ok(d) => e.data = Some(d),
                            Err((msg, hint)) if hint.is_empty() => self
                                .errors
                                .push(CompileError::resolve(msg, c.span.clone(), self.source)),
                            Err((msg, hint)) => self.errors.push(CompileError::resolve_with_hint(
                                msg,
                                c.span.clone(),
                                self.source,
                                hint,
                            )),
                        }
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &mut m.body {
                        self.items(body);
                    }
                }
                _ => {}
            }
        }
    }

    fn load(&mut self, name: &str) -> Result<EmbedData, (String, String)> {
        if let Some(d) = self.loaded.get(name) {
            return Ok(d.clone());
        }
        let Some(root) = self.root else {
            return Err((
                format!(
                    "`embed(\"{}\")` needs a project: the data file is declared in fastc.toml",
                    name
                ),
                format!(
                    "put the program in a project (`fastc init`) and declare the file: \
                     `[embed] {} = \"data/{}.bin\"`",
                    name, name
                ),
            ));
        };
        let manifest = self
            .manifest
            .get_or_insert_with(|| {
                Manifest::load(&root.join("fastc.toml")).map_err(|e| e.to_string())
            })
            .clone()
            .map_err(|e| (e, String::new()))?;
        let Some(spec) = manifest.embed.get(name) else {
            let known: Vec<&String> = manifest.embed.keys().collect();
            return Err((
                format!("no embedded data file `{}` in fastc.toml", name),
                if known.is_empty() {
                    format!(
                        "declare it in fastc.toml: `[embed] {} = \"data/{}.bin\"`",
                        name, name
                    )
                } else {
                    format!(
                        "declare it in fastc.toml's [embed] table (declared: {})",
                        known
                            .iter()
                            .map(|k| k.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
            ));
        };
        let (entry, bytes) = load_entry(root, name, spec).map_err(|e| (e, String::new()))?;
        let lock = self
            .lock
            .get_or_insert_with(|| read_lock(root))
            .clone()
            .map_err(|e| (e, String::new()))?;
        check_lock(&lock, &entry).map_err(|e| (e, CHANGED_HINT.to_string()))?;
        let data = EmbedData {
            path: entry.path,
            sha256: entry.sha256,
            bytes,
        };
        self.loaded.insert(name.to_string(), data.clone());
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_print_as_c_constants_of_their_type() {
        let s = |bytes, signed| Scalar { bytes, signed };
        assert_eq!(s(1, false).c_literal(&[255]), "255");
        assert_eq!(s(1, true).c_literal(&[255]), "-1");
        assert_eq!(s(2, true).c_literal(&[0x00, 0x80]), "-32768");
        assert_eq!(s(4, false).c_literal(&[1, 0, 0, 0]), "1u");
        assert_eq!(s(4, true).c_literal(&[0, 0, 0, 0x80]), "(-2147483647 - 1)");
        assert_eq!(
            s(8, true).c_literal(&[0, 0, 0, 0, 0, 0, 0, 0x80]),
            "(-INT64_C(9223372036854775807) - 1)"
        );
        assert_eq!(
            s(8, true).c_literal(&[0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
            "INT64_C(-257)"
        );
        assert_eq!(
            s(8, false).c_literal(&[0xff; 8]),
            "UINT64_C(18446744073709551615)"
        );
    }

    #[test]
    fn elements_are_fixed_width_integers_or_structs_of_them() {
        let none = |_: &str| None;
        let u16t = TypeExpr::Primitive(PrimitiveType::U16);
        assert_eq!(element_layout(&u16t, &none).unwrap().len(), 1);
        let us = TypeExpr::Primitive(PrimitiveType::Usize);
        assert!(
            element_layout(&us, &none)
                .unwrap_err()
                .contains("different width")
        );
        let rec = |name: &str| {
            (name == "R").then(|| {
                vec![
                    TypeExpr::Primitive(PrimitiveType::U32),
                    TypeExpr::Primitive(PrimitiveType::I8),
                ]
            })
        };
        let l = element_layout(&TypeExpr::Named("R".into()), &rec).unwrap();
        assert_eq!(element_size(&l), 5);
        assert!(element_layout(&TypeExpr::Named("Q".into()), &rec).is_err());
    }
}
