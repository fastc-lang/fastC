//! RFC 0029. Use the *same* compiler invocation for frames and edges.
//! In particular, a source call graph would miss the entry wrapper, runtime
//! functions and libc calls introduced while compiling the C.
use crate::{diag::CompileError, panics::CFacts};
use std::{collections::BTreeMap, fs, io, process::Command};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Bound {
    pub bytes: Option<u64>,
    pub limit: Option<u64>,
    pub reason: Option<String>,
}
pub type Report = BTreeMap<String, Bound>;
type Bounds = BTreeMap<String, Result<u64, String>>;
type Graph = BTreeMap<String, Frame>;

// A strictly decreasing unsigned parameter can take at most 2^width
// distinct values, including zero. Only use unconditional termination
// proofs: an unchecked entry must not invalidate the activation bound.
fn bound_self_calls(
    graph: &mut Graph,
    facts: &BTreeMap<String, CFacts>,
    items: &[crate::ast::Item],
    prefix: &str,
    verdicts: &[crate::termination::FnTermination],
) {
    use crate::ast::{Expr, Item, PrimitiveType, TypeExpr};
    for item in items {
        if let Item::Mod(m) = item
            && let Some(body) = &m.body
        {
            bound_self_calls(
                graph,
                facts,
                body,
                &format!("{prefix}{}__", m.name),
                verdicts,
            );
        }
        let Item::Fn(f) = item else { continue };
        let Some(measure) = &f.decreases else {
            continue;
        };
        let [Expr::Ident { name, .. }] = measure.exprs.as_slice() else {
            continue;
        };
        let Some(param) = f.params.iter().find(|p| p.name == *name) else {
            continue;
        };
        let depth = match param.ty {
            TypeExpr::Primitive(PrimitiveType::U8) => 1u64 << 8,
            TypeExpr::Primitive(PrimitiveType::U16) => 1u64 << 16,
            TypeExpr::Primitive(PrimitiveType::U32) => 1u64 << 32,
            _ => continue,
        };
        let key = format!("{prefix}{}", f.name);
        if !f.requires.is_empty()
            || f.implements.is_some()
            || !crate::termination::verdict(verdicts, &key).is_some_and(|v| {
                v.user && v.recursive && v.proven && !v.trusted && v.assumes.is_empty()
            })
        {
            continue;
        }
        let Some(fact) = facts.get(&key) else {
            continue;
        };
        let Some(frame) = graph.get_mut(&fact.c_name) else {
            continue;
        };
        // At peak, every active invocation holds its own frame, but
        // only the deepest can be inside another callee. Keep all other
        // edges, including mutual cycles, for the ordinary solver.
        if frame.calls.contains(&fact.c_name) {
            frame.calls.retain(|target| target != &fact.c_name);
            frame.size = frame.size.and_then(|n| n.checked_mul(depth));
        }
    }
}

pub(crate) fn analyze(
    c: &str,
    facts: &BTreeMap<String, CFacts>,
    file: &crate::ast::File,
    verdicts: &[crate::termination::FnTermination],
    source: &str,
) -> Result<Report, CompileError> {
    let mut graph = tempfile::tempdir()
        .and_then(|tmp| compile(c, tmp.path()))
        .map_err(|e| {
            CompileError::type_error(format!("cannot measure stack frames: {e}"), 0..0, source)
        })?;
    bound_self_calls(&mut graph, facts, &file.items, "", verdicts);
    let bounds = solve(graph);
    let mut report = Report::new();
    for (name, f) in facts {
        if !f.user && f.stack_limit.is_none() {
            continue;
        }
        let result = bounds
            .get(&f.c_name)
            .cloned()
            .unwrap_or_else(|| Err("missing frame".into()));
        if let Some(limit) = f.stack_limit {
            let problem = match &result {
                Ok(n) if *n <= limit => None,
                Ok(n) => Some(format!("bound is {n} bytes")),
                Err(reason) => Some(format!("unknown bound ({reason})")),
            };
            if let Some(problem) = problem {
                return Err(CompileError::type_error(
                    format!("@stack(<= {limit}) failed for {name}: {problem}"),
                    f.span.clone(),
                    source,
                ));
            }
        }
        report.insert(
            name.clone(),
            Bound {
                bytes: result.as_ref().ok().copied(),
                limit: f.stack_limit,
                reason: result.err(),
            },
        );
    }
    Ok(report)
}

fn compiler() -> Command {
    if cfg!(windows) {
        let mut cmd = Command::new("clang");
        cmd.arg("--target=x86_64-pc-windows-msvc");
        cmd
    } else {
        Command::new("cc")
    }
}

fn compile(c: &str, dir: &std::path::Path) -> io::Result<Graph> {
    if !cfg!(all(
        any(target_os = "linux", windows),
        target_arch = "x86_64"
    )) {
        return Err(io::Error::other(
            "stack analysis requires x86-64 Linux cc or Windows clang",
        ));
    }
    crate::runtime::write_into(dir)?;
    fs::write(dir.join("unit.c"), c)?;
    let mut cmd = compiler();
    if cfg!(windows) {
        cmd.arg("-fverbose-asm");
    }
    let output = cmd
        .current_dir(dir)
        .args([
            "-O0",
            "-m64",
            "-mno-red-zone",
            "-fno-optimize-sibling-calls",
            "-fstack-usage",
            "-S",
            "unit.c",
            "-o",
            "unit.s",
        ])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    let asm = fs::read_to_string(dir.join("unit.s"))?;
    let asm = if cfg!(windows) {
        coff_functions(&asm)?
    } else {
        asm
    };
    frames(&fs::read_to_string(dir.join("unit.su"))?, &asm)
}

// Normalize Clang's COFF function boundaries for the shared AT&T call
// scanner. Leaf functions may have no .seh_proc. Require the matching
// label and both verbose assembly markers, even for a zero-byte frame.
fn coff_functions(asm: &str) -> io::Result<String> {
    use std::fmt::Write;
    let bad = || io::Error::other("unsupported Clang COFF function boundaries");
    let mut text = String::new();
    let mut current = None;
    let mut labelled = false;
    for line in asm.lines() {
        let (code, comment) = line.split_once('#').unwrap_or((line, ""));
        let code = code.trim();
        if let Some(name) = comment.trim().strip_prefix("-- Begin function ") {
            if current.is_some()
                || name.is_empty()
                || !matches!(
                    code.split_whitespace().next(),
                    None | Some(".globl" | ".p2align")
                )
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(bad());
            }
            current = Some(name);
            labelled = false;
            writeln!(text, ".type {name}, @function").unwrap();
        } else if comment.trim() == "-- End function" {
            let name = current.take().ok_or_else(bad)?;
            if !labelled || !code.is_empty() {
                return Err(bad());
            }
            writeln!(text, ".size {name}, .-{name}").unwrap();
        } else if let Some(name) = current {
            if code.strip_suffix(':') == Some(name) {
                if labelled {
                    return Err(bad());
                }
                labelled = true;
            }
            writeln!(text, "{code}").unwrap();
        }
    }
    if current.is_some() || text.is_empty() {
        return Err(bad());
    }
    Ok(text)
}

#[derive(Default)]
struct Frame {
    size: Option<u64>,
    calls: Vec<String>,
}

fn frames(usage: &str, asm: &str) -> io::Result<Graph> {
    let mut sizes = BTreeMap::new();
    for line in usage.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [location, bytes, kind] = fields.as_slice() else {
            return Err(io::Error::other("unrecognised stack usage record"));
        };
        let name = location.rsplit(':').next().unwrap();
        // GCC includes the return address, Clang can omit it. Charge
        // another word in both cases to stay conservative.
        let size = bytes
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_add(8))
            .filter(|_| *kind == "static");
        if sizes.insert(name, size).is_some() {
            return Err(io::Error::other("ambiguous stack usage record"));
        }
    }

    // GCC and Clang ELF assembly, AT&T syntax. Only accept complete
    // function definitions. Indirect calls have no matching definition.
    let mut graph = BTreeMap::new();
    let mut current = None;
    for line in asm.lines() {
        let line = line.split('#').next().unwrap().trim();
        let mut words = line.split_whitespace();
        let Some(op) = words.next() else { continue };
        if op == ".type" && line.ends_with("@function") {
            let name = line[5..].split(',').next().unwrap().trim();
            if current.is_some() || graph.contains_key(name) {
                return Err(io::Error::other("ambiguous assembly function"));
            }
            current = Some((
                name,
                Frame {
                    size: sizes.get(name).copied().flatten(),
                    calls: vec![],
                },
            ));
        } else if let Some((name, frame)) = &mut current {
            match op {
                ".size" if line[5..].split(',').next().unwrap().trim() == *name => {
                    let (name, frame) = current.take().unwrap();
                    graph.insert(name.to_owned(), frame);
                }
                "call" | "callq" => {
                    let target = words.next().unwrap_or_default();
                    frame
                        .calls
                        .push(target.strip_suffix("@PLT").unwrap_or(target).into());
                }
                // Only local jumps can be part of the current function.
                "jmp" | "jmpq" if !words.next().is_some_and(|t| t.starts_with(".L")) => {
                    frame.size = None
                }
                _ if words.any(|w| matches!(w, "call" | "callq")) => frame.size = None,
                _ => {}
            }
        }
    }
    if graph.is_empty() || current.is_some() {
        return Err(io::Error::other("unsupported assembly format"));
    }
    Ok(graph)
}

// Resolve leaves first. Each call site contributes one pending edge,
// including repeated calls to the same function. What remains after the
// queue drains is a cycle or reaches one.
fn solve(graph: BTreeMap<String, Frame>) -> Bounds {
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    let mut pending = BTreeMap::new();
    let mut ready = Vec::new();
    for (name, frame) in &graph {
        let mut count = 0;
        for target in &frame.calls {
            if graph.contains_key(target) {
                callers.entry(target).or_default().push(name);
                count += 1;
            }
        }
        if count == 0 {
            ready.push(name.as_str());
        }
        pending.insert(name.as_str(), count);
    }

    let mut results = Bounds::new();
    while let Some(name) = ready.pop() {
        let frame = &graph[name];
        let peak = frame.calls.iter().try_fold(0u64, |max, c| {
            let callee = results
                .get(c)
                .ok_or_else(|| format!("unresolved call to {c}"))?;
            callee.clone().map(|n| max.max(n))
        });
        let result = peak.and_then(|peak| {
            let size = frame
                .size
                .ok_or_else(|| format!("no static frame for {name}"))?;
            size.checked_add(peak)
                .ok_or_else(|| "stack bound overflow".to_string())
        });
        results.insert(name.to_owned(), result);
        for caller in callers.remove(name).unwrap_or_default() {
            let count = pending.get_mut(caller).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(caller);
            }
        }
    }
    for (name, count) in pending {
        if count > 0 {
            results.insert(
                name.to_owned(),
                Err("recursion without a proven depth".into()),
            );
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coff_checks_leaf_labels_edges_and_complete_boundaries() {
        let usage = "C:\\dir\\u.c:1:root\t40\tstatic\nu.c:2:leaf\t0\tstatic\n";
        let asm = ".globl root # -- Begin function root\nroot: # @root\n.seh_proc root\n\
                   callq leaf\nretq\n.seh_endproc\n# -- End function\n\
                   .p2align 4 # -- Begin function leaf\nleaf: # @leaf\nretq\n# -- End function\n";
        let analyze = |text: &str| frames(usage, &coff_functions(text)?).map(solve);
        let map = analyze(asm).unwrap();
        assert_eq!(map["leaf"], Ok(8));
        assert_eq!(map["root"], Ok(56));
        for target in ["*%rax", "__chkstk", "root"] {
            let graph = analyze(&asm.replace("callq leaf", &format!("callq {target}"))).unwrap();
            assert!(graph["root"].is_err());
        }
        assert!(analyze(&asm.replace("leaf:", "wrong:")).is_err());
        assert!(analyze(&asm.replace(".globl root", "callq leaf")).is_err());
        assert!(analyze(&asm.replacen("# -- End function", "", 1)).is_err());
        assert!(
            analyze(&asm.replace("# -- End function", "callq leaf # -- End function")).is_err()
        );
        assert!(analyze(&asm.repeat(2)).is_err());
    }

    #[test]
    fn frames_and_edges() {
        let mut asm = String::new();
        let mut usage = String::new();
        for (name, bytes, kind, calls) in [
            ("root", 24, "static", "call a\ncallq b"),
            ("a", 40, "static", ""),
            ("b", 8, "static", "call a"),
            ("cycle", 8, "static", "call other"),
            ("other", 8, "static", "call cycle"),
            ("indirect", 8, "static", "call *%rax"),
            ("foreign", 8, "static", "call puts@PLT"),
            ("dynamic", 8, "dynamic", ""),
            ("caller", 8, "static", "call dynamic"),
            ("huge", u64::MAX - 8, "static", "call a"),
        ] {
            usage.push_str(&format!("unit.c:1:1:{name}\t{bytes}\t{kind}\n"));
            asm.push_str(&format!(
                ".type {name}, @function\n{name}:\n{calls}\n.size {name}, .-{name}\n"
            ));
        }
        let map = solve(frames(&usage, &asm).unwrap());
        assert_eq!(map["root"], Ok(32 + 16 + 48));
        for name in [
            "cycle", "other", "indirect", "foreign", "dynamic", "caller", "huge",
        ] {
            assert!(map[name].is_err(), "{name}");
        }
    }

    // Cross-check the bound against the stack pointer in a real nested
    // call, starting just before entry and including a large local array.
    // Keep this synthetic leaf closed even with distro stack protectors.
    // A call to __stack_chk_fail would correctly make the bound unknown.
    #[cfg(all(any(target_os = "linux", windows), target_arch = "x86_64"))]
    #[test]
    fn measured_peak_fits() {
        let c = r#"
#include <stdio.h>
#include <stdint.h>
__attribute__((no_stack_protector))
uintptr_t leaf(void) {
    volatile char buf[1024];
    buf[0] = 1;
    uintptr_t sp;
    __asm__ volatile ("mov %%rsp, %0" : "=r"(sp));
    return sp;
}
uintptr_t entry(void) { return leaf(); }
int main(void) {
    uintptr_t start;
    __asm__ volatile ("mov %%rsp, %0" : "=r"(start));
    printf("%llu", (unsigned long long)(start - entry()));
    return 0;
}
"#;
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("measure.exe");
        let bound = solve(compile(c, tmp.path()).unwrap())["entry"]
            .clone()
            .unwrap();
        // Link exactly the assembly whose call edges were counted.
        assert!(
            compiler()
                .current_dir(tmp.path())
                .args(["unit.s", "-o"])
                .arg(&exe)
                .status()
                .unwrap()
                .success()
        );
        let output = Command::new(exe).output().unwrap();
        let measured = String::from_utf8(output.stdout)
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert!((1024..=bound).contains(&measured), "{measured} vs {bound}");
    }
}
