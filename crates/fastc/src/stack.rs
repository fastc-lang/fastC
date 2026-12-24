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

pub(crate) fn analyze(
    c: &str,
    facts: &BTreeMap<String, CFacts>,
    source: &str,
) -> Result<Report, CompileError> {
    let bounds = tempfile::tempdir()
        .and_then(|tmp| compile(c, tmp.path()))
        .map_err(|e| {
            CompileError::type_error(format!("cannot measure stack frames: {e}"), 0..0, source)
        })?;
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

fn compile(c: &str, dir: &std::path::Path) -> io::Result<Bounds> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Err(io::Error::other("stack analysis requires Linux x86-64 cc"));
    }
    crate::runtime::write_into(dir)?;
    fs::write(dir.join("unit.c"), c)?;
    let output = Command::new("cc")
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
    bounds(
        &fs::read_to_string(dir.join("unit.su"))?,
        &fs::read_to_string(dir.join("unit.s"))?,
    )
}

#[derive(Default)]
struct Frame {
    size: Option<u64>,
    calls: Vec<String>,
}

fn bounds(usage: &str, asm: &str) -> io::Result<Bounds> {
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
    Ok(solve(graph))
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
        let map = bounds(&usage, &asm).unwrap();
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
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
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
    printf("%lu", start - entry());
    return 0;
}
"#;
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("measure");
        let bound = compile(c, tmp.path()).unwrap()["entry"].clone().unwrap();
        // Link exactly the assembly whose call edges were counted.
        assert!(
            Command::new("cc")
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
