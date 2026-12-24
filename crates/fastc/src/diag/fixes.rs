//! Fix hints for the mistakes coding agents make most (since 1.6).
//!
//! The agent benchmarks (`benchmarks/agent-guidance/ANALYSIS.md`) showed
//! the same few compile errors in many runs, each costing a repair round
//! trip, often with an error that named the symptom but not the fastC
//! spelling of the fix (`expected identifier` for `let ok = ...`,
//! `undefined name 'mut_addr'`). When an error is built without a hint,
//! [`hint_for`] looks at its message and the source under its span and,
//! for those mistakes, supplies the exact fix with a one-line example.

use crate::lexer::Span;

/// Which constructor built the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Parse,
    Resolve,
    Type,
}

/// Words the lexer reserves that agents reach for as names. Not every
/// keyword: only those that read like ordinary identifiers.
const NAME_LIKE_KEYWORDS: &[&str] = &[
    "ok",
    "err",
    "some",
    "none",
    "ref",
    "mref",
    "raw",
    "rawm",
    "own",
    "slice",
    "arr",
    "opt",
    "res",
    "at",
    "addr",
    "addrm",
    "deref",
    "cast",
    "bytes",
    "cstr",
    "discard",
    "default",
    "case",
    "defer",
    "impl",
    "trait",
    "mod",
    "use",
    "pub",
    "opaque",
    "unwrap",
    "become",
    "bit_cast",
    "mul_hi",
    "unwrap_or",
    "unwrap_err",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "sizeof",
    "switch",
    "extern",
    "unsafe",
    "const",
];

/// Names agents guess for `addrm`.
const ADDRM_GUESSES: &[&str] = &[
    "mut_addr",
    "addr_mut",
    "maddr",
    "mutaddr",
    "addrmut",
    "mut_ref",
    "ref_mut",
    "mutref",
    "borrow_mut",
    "addr_of_mut",
    "mref_of",
];

/// Names agents guess for `addr`.
const ADDR_GUESSES: &[&str] = &["addr_of", "ref_of", "borrow", "address_of"];

/// The hint for an error built without one, if it is a known mistake.
pub fn hint_for(kind: Kind, message: &str, span: &Span, src: &str) -> Option<String> {
    let at = src.get(span.start..).unwrap_or("");
    let word: String = at
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    match kind {
        Kind::Parse => parse_hint(message, span, src, at, &word),
        Kind::Resolve => resolve_hint(message),
        Kind::Type => type_hint(
            message,
            src.get(span.start..span.end.min(src.len())).unwrap_or(""),
        ),
    }
}

fn parse_hint(message: &str, span: &Span, src: &str, at: &str, word: &str) -> Option<String> {
    if message == "expected identifier" && NAME_LIKE_KEYWORDS.contains(&word) {
        return Some(format!(
            "`{word}` is a reserved word in fastC and can't name a variable, parameter, \
             field or function; rename it, e.g. `{word}_v` (also reserved: ok, err, some, \
             none, ref, at, slice, opt, res, addr, cast, bytes, opaque)"
        ));
    }
    if message == "expected '(' after 'none'" {
        return Some("`none` names the type it holds: `return none(i32);`".to_string());
    }
    if message == "expected '(' after 'for'" {
        return Some(
            "`for` keeps its parentheses: `for (let i: usize = 0; i < n; i += 1) { }`".to_string(),
        );
    }
    if message == "expected ';'" && at.starts_with('[') {
        return Some(
            "fastC has no `v[i]` indexing: `vec::get(addr(v), i)` for a `Vec`, `at(s, i)` for a \
             slice (and `vec::push(addrm(v), x)` to add)"
                .to_string(),
        );
    }
    if message == "expected ';'" && at.starts_with('}') {
        return Some(
            "every statement ends with `;`, and there is no implicit return: `return x;`"
                .to_string(),
        );
    }
    if message == "expected expression" {
        if at.starts_with('&') {
            return Some(
                "fastC has no `&`: `addr(x)` gives a `ref(T)`, `addrm(x)` an `mref(T)`, \
                 e.g. `vec::push(addrm(v), 1);`"
                    .to_string(),
            );
        }
        let before = span
            .start
            .checked_sub(1)
            .and_then(|s| src.get(s..span.start + 1))
            .unwrap_or("");
        if before == "++" || before == "--" {
            return Some(format!(
                "fastC has no `{before}`: write `i {}= 1;`",
                &before[..1]
            ));
        }
    }
    None
}

fn resolve_hint(message: &str) -> Option<String> {
    let name = message
        .strip_prefix("undefined name '")
        .and_then(|r| r.strip_suffix('\''))?;
    if ADDRM_GUESSES.contains(&name) {
        return Some(
            "a mutable reference is `addrm(x)` (an `mref(T)`); a read-only one is `addr(x)`: \
             `vec::push(addrm(v), 1);`"
                .to_string(),
        );
    }
    if ADDR_GUESSES.contains(&name) {
        return Some(
            "a reference is `addr(x)` (a `ref(T)`), or `addrm(x)` (an `mref(T)`) to change \
             it: `vec::len(addr(v))`"
                .to_string(),
        );
    }
    None
}

fn type_hint(message: &str, text: &str) -> Option<String> {
    if let Some(rest) = message.strip_prefix("type mismatch: expected `") {
        if rest.starts_with("mref(") && rest.contains("got `ref(") {
            return Some(
                "this parameter is changed by the callee: pass `addrm(x)` instead of `addr(x)`, \
                 e.g. `vec::push(addrm(v), 1);`"
                    .to_string(),
            );
        }
        if rest.starts_with("ref(") && rest.contains("got `mref(") {
            return Some(
                "this parameter is read-only: pass `addr(x)` instead of `addrm(x)`".to_string(),
            );
        }
        if rest.starts_with("Vec[") && rest.contains("got `Vec[") && text.contains("vec::new") {
            return Some(
                "`vec::new(seed)` takes its element type from the seed: \
                 `let v: Vec[u8] = vec::new(cast(u8, 0));`"
                    .to_string(),
            );
        }
    }
    if message.starts_with("cannot cast `bool` to") {
        return Some(
            "a `bool` is not a number; branch instead: `if ok_v { return 1; } return 0;`"
                .to_string(),
        );
    }
    if message.starts_with("cannot call non-function type") {
        let method = text.split('(').next().unwrap_or("");
        if method.ends_with(".len") {
            return Some(
                "`len` is a field, not a method: `v.len` (or `vec::len(addr(v))`)".to_string(),
            );
        }
        if method.contains('.') {
            return Some(
                "fastC has no methods: call the module's function with a reference, \
                 e.g. `vec::push(addrm(v), x)`, `str::len(addr(s))`"
                    .to_string(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(kind: Kind, message: &str, src: &str, needle: &str) -> Option<String> {
        let start = src.find(needle).expect("needle");
        hint_for(kind, message, &(start..start + needle.len()), src)
    }

    #[test]
    fn reserved_word_as_name() {
        let h = hint(
            Kind::Parse,
            "expected identifier",
            "let ok: bool = true;",
            "ok",
        )
        .unwrap();
        assert!(h.contains("`ok` is a reserved word"), "{h}");
        assert!(
            hint(Kind::Parse, "expected identifier", "let 1: i32 = 0;", "1").is_none(),
            "a non-keyword gets no hint"
        );
    }

    #[test]
    fn reference_guesses() {
        let h = hint(
            Kind::Resolve,
            "undefined name 'mut_addr'",
            "vec::push(mut_addr(v), 1);",
            "mut_addr",
        )
        .unwrap();
        assert!(h.contains("addrm(x)"));
        assert!(
            hint(
                Kind::Resolve,
                "undefined name 'frobnicate'",
                "frobnicate",
                "frobnicate"
            )
            .is_none()
        );
    }

    #[test]
    fn ref_mref_mismatch() {
        let h = hint(
            Kind::Type,
            "type mismatch: expected `mref(Vec[i32])`, got `ref(Vec[i32])`",
            "vec::push(addr(v), 1)",
            "addr(v)",
        )
        .unwrap();
        assert!(h.contains("addrm(x)"));
    }

    #[test]
    fn index_brackets_and_increment() {
        let src = "return v[0];";
        let h = hint(Kind::Parse, "expected ';'", src, "[").unwrap();
        assert!(h.contains("vec::get"));
        let src = "i++;";
        let h = hint_for(Kind::Parse, "expected expression", &(2..3), src).unwrap();
        assert!(h.contains("i += 1"), "{h}");
    }

    #[test]
    fn vec_seed_and_bool_cast() {
        let src = "let v: Vec[u8] = vec::new(0);";
        let h = hint(
            Kind::Type,
            "type mismatch: expected `Vec[u8]`, got `Vec[i32]`",
            src,
            "let v: Vec[u8] = vec::new(0);",
        )
        .unwrap();
        assert!(h.contains("cast(u8, 0)"));
        assert!(
            hint(
                Kind::Type,
                "cannot cast `bool` to `i32`",
                "cast(i32, a)",
                "cast(i32, a)"
            )
            .is_some()
        );
    }
}
