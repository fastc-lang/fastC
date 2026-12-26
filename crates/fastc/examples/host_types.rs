//! Prototype for #308 A.2. Generate only explicitly requested root items.
//! See docs/ffi.md for the supported subset and how to use the output.
use fastc::ast::{Item, Repr, TypeExpr};
use fastc::consteval::{Table, Value};
use std::collections::BTreeSet;
use std::fmt::Write;

fn ident(name: &str) -> Result<String, String> {
    // Raw identifiers handle Rust keywords such as `type`; these names
    // are invalid even as raw identifiers.
    if matches!(name, "_" | "crate" | "super" | "self" | "Self")
        || !name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
        || !name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
    {
        return Err(format!("unsupported Rust identifier: {name}"));
    }
    Ok(format!("r#{name}"))
}

fn scalar(ty: &TypeExpr, name: &str) -> Result<&'static str, String> {
    match ty {
        TypeExpr::Primitive(p) if !p.is_float() => Ok(p.name()),
        _ => Err(format!("{name}: expected an integer or bool")),
    }
}

fn generate(source: &str, path: &str, names: &[String]) -> Result<String, String> {
    let mut wanted: BTreeSet<_> = names.iter().map(String::as_str).collect();
    if wanted.is_empty() || wanted.len() != names.len() {
        return Err("provide one or more distinct root item names".into());
    }
    fastc::check(source, path).map_err(|e| e.to_string())?;
    let file = fastc::parse(source, path).map_err(|e| e.to_string())?;
    let table = Table::new(&file.items);
    let mut out = String::from("// Generated from fastC. Regenerate when the interface changes.\n");
    for item in &file.items {
        match item {
            Item::Const(c) if wanted.remove(c.name.as_str()) => {
                let ty = scalar(&c.ty, &c.name)?;
                let value = match table.value_of(&c.name) {
                    Some(Value::Int(i)) => i.to_string(),
                    Some(Value::Bool(b)) => b.to_string(),
                    None => return Err(format!("{}: no target-independent value", c.name)),
                };
                writeln!(out, "pub const {}: {ty} = {value};", ident(&c.name)?).unwrap();
            }
            Item::Struct(s) if wanted.remove(s.name.as_str()) => {
                if !matches!(s.repr, Some(Repr::C)) || !s.generics.is_empty() || s.fields.is_empty()
                {
                    return Err(format!(
                        "{}: expected nonempty, concrete @repr(C) struct",
                        s.name
                    ));
                }
                writeln!(out, "#[repr(C)]\npub struct {} {{", ident(&s.name)?).unwrap();
                for field in &s.fields {
                    let ty = scalar(&field.ty, &field.name)?;
                    writeln!(out, "    pub {}: {ty},", ident(&field.name)?).unwrap();
                }
                out.push_str("}\n");
            }
            _ => {}
        }
    }
    if !wanted.is_empty() {
        return Err(format!("unknown or unsupported root items: {wanted:?}"));
    }
    Ok(out)
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: host_types FILE.fc NAME ...")?;
    let source = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let module = generate(&source, &path, &args.collect::<Vec<_>>())?;
    print!("{module}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_folded_constants_and_layout_in_source_order() {
        let source = "const BASE: u32 = 40;\npub const EVENT: u32 = BASE + 2;\n\
                      @repr(C)\npub struct Event { kind: u32, count: i64, }\n";
        let module = generate(source, "types.fc", &["Event".into(), "EVENT".into()]).unwrap();
        assert!(!module.contains("BASE"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("types.rs");
        std::fs::write(
            &file,
            format!("{module}\nconst _: () = assert!(EVENT == 42 && core::mem::offset_of!(Event, kind) == 0);"),
        )
        .unwrap();
        assert!(
            std::process::Command::new("rustc")
                .args(["--edition=2024", "--crate-type=lib", "--emit=metadata"])
                .arg(file)
                .current_dir(dir.path())
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn unsupported_requests_fail_as_a_unit() {
        let source = "const N: i32 = 1;\nstruct Private { x: i32, }\n\
                      @repr(C)\nstruct Buffer { data: raw(u8), }\n";
        for name in ["Missing", "Private", "Buffer"] {
            let err = generate(source, "types.fc", &["N".into(), name.into()]).unwrap_err();
            assert!(err.contains(name) || err.contains("data"), "{err}");
        }
    }
}
