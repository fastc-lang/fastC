//! The cvc5 backend (#90): the second SMT solver.
//!
//! fastC generates one SMT-LIB 2 script per query (`QF_BV`, `let`,
//! `declare-const`, `check-sat`, `get-model`), written for Z3. cvc5 reads
//! the same script with two changes, made by [`script`]:
//!
//! - Z3's `(set-option :rlimit N)` becomes cvc5's own deterministic
//!   budget, `(set-option :rlimit-per M)` with `M = `[`rlimit_for`]`(N)`.
//!   cvc5 counts resource units (rewrite steps, SAT conflicts, theory
//!   checks) the way Z3 counts its rlimit: the same binary, script and
//!   limit give the same answer under any machine load. The units are
//!   not Z3's; [`rlimit_for`] says how the limit maps.
//! - `(set-option :produce-models true)` is added: cvc5 only answers
//!   `(get-model)` with it.
//!
//! Scripts with Z3's optimisation extension (`minimize`, used to shrink a
//! counterexample) are never sent to cvc5.
//!
//! cvc5 is found like Z3: [`CVC5_ENV`] (`FASTC_CVC5`) when set, else
//! `cvc5` on `PATH` (`cvc5.exe` and the other `PATHEXT` names on
//! Windows).

use std::ffi::OsString;
use std::path::PathBuf;

/// Environment variable naming the cvc5 binary. When set (and not empty)
/// it is used instead of searching `PATH`; a value that is not a file is
/// an error whenever cvc5 is asked for, never a silent fallback.
pub const CVC5_ENV: &str = "FASTC_CVC5";

/// cvc5's per-query resource limit for a Z3 `rlimit` of `z3_rlimit`: the
/// same number, in cvc5's own units. At least 1: cvc5 reads 0 as "no
/// limit".
///
/// Calibrated with cvc5 1.5.0 and Z3 5.5.0 on every query of the
/// examples, the showcase and the test suite (the discharge corpus, the
/// adversarial corpus and the generated soundness programs included),
/// each run without a limit: on the 3,072 queries both answer, cvc5
/// spends between 0.0002 and 3,100 times Z3's units (median 1.45: a
/// trivial query costs cvc5 about 2,000 units of set-up, a hard one far
/// fewer than Z3), and never more than 951,750. With the same number, no
/// query Z3 decides within a limit of 500,000 or more is left undecided by
/// cvc5 for want of budget; a smaller share (`/ 2`, `/ 5`, ...) loses
/// some at every limit below the default. cvc5's units are coarser than
/// Z3's (one is a rewrite step or a SAT conflict), so a query that spends
/// the whole limit in SAT search takes cvc5 longer than Z3; the
/// wall-clock safety net bounds it. The mapping is part of every cvc5
/// script, so of every cache key.
pub fn rlimit_for(z3_rlimit: u64) -> u64 {
    z3_rlimit.max(1)
}

/// The script cvc5 runs for Z3 script `z3_script` (whose resource limit
/// was `z3_rlimit`): the same assertions with cvc5's budget and model
/// generation switched on. `None` for a script that uses Z3's
/// optimisation extension (`minimize`), which cvc5 does not support.
pub fn script(z3_script: &str, z3_rlimit: u64) -> Option<String> {
    if z3_script.contains("(minimize ") || z3_script.contains("(maximize ") {
        return None;
    }
    let mut out = String::with_capacity(z3_script.len() + 64);
    out.push_str("(set-option :produce-models true)\n");
    out.push_str(&format!(
        "(set-option :rlimit-per {})\n",
        rlimit_for(z3_rlimit)
    ));
    for line in z3_script.lines() {
        if line.trim_start().starts_with("(set-option :rlimit ") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

/// Where cvc5 is, given the values of `FASTC_CVC5`, `PATH` and (on
/// Windows only, else `None`) `PATHEXT`. Same rules as
/// [`super::locate_z3`].
pub fn locate_cvc5(
    fastc_cvc5: Option<OsString>,
    path: Option<OsString>,
    pathext: Option<Option<OsString>>,
) -> Result<Option<PathBuf>, String> {
    super::smt::locate_solver("cvc5", CVC5_ENV, fastc_cvc5, path, pathext)
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z3_SCRIPT: &str = "(set-option :rlimit 1000)\n(set-logic QF_BV)\n\
        (declare-const x (_ BitVec 8))\n(assert (not (bvule x x)))\n(check-sat)\n(get-model)\n";

    #[test]
    fn script_swaps_the_budget_and_asks_for_models() {
        let s = script(Z3_SCRIPT, 1000).unwrap();
        assert!(s.starts_with("(set-option :produce-models true)\n"), "{s}");
        assert!(s.contains("(set-option :rlimit-per 1000)\n"), "{s}");
        assert!(!s.contains("(set-option :rlimit 1000)"), "{s}");
        assert!(s.contains("(set-logic QF_BV)\n"), "{s}");
        assert!(s.ends_with("(check-sat)\n(get-model)\n"), "{s}");
    }

    #[test]
    fn optimisation_scripts_are_not_for_cvc5() {
        let min = Z3_SCRIPT.replace("(check-sat)", "(minimize x)\n(check-sat)");
        assert!(script(&min, 1000).is_none());
    }

    #[test]
    fn the_mapped_budget_is_never_unlimited() {
        assert_eq!(rlimit_for(0), 1);
        assert_eq!(rlimit_for(1), 1);
        assert_eq!(
            rlimit_for(crate::discharge::DEFAULT_SMT_RLIMIT),
            crate::discharge::DEFAULT_SMT_RLIMIT
        );
    }

    #[test]
    fn locate_finds_cvc5_and_honours_the_override() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("cvc5"), b"").unwrap();
        let path = Some(std::env::join_paths([d.path()]).unwrap());
        assert_eq!(
            locate_cvc5(None, path.clone(), None).unwrap(),
            Some(d.path().join("cvc5"))
        );
        let w = tempfile::tempdir().unwrap();
        std::fs::write(w.path().join("cvc5.exe"), b"").unwrap();
        let wpath = Some(std::env::join_paths([w.path()]).unwrap());
        assert_eq!(
            locate_cvc5(None, wpath, Some(None)).unwrap(),
            Some(w.path().join("cvc5.exe"))
        );
        let err = locate_cvc5(Some(d.path().join("nope").into()), path, None).unwrap_err();
        assert!(err.contains(CVC5_ENV), "{err}");
    }
}
