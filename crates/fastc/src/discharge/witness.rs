//! Bounded diagnostic replay for loop postconditions (#431).
//! Never change proof status, solver evidence or the generated checks.
use super::{ContractObligation, Lowered, Status};
use crate::ast::{PrimitiveType, TypeExpr};
use crate::vir::Ty;
use crate::vir::eval::{Evaluator, Outcome, Value};

pub(super) fn explain_loop(lw: &Lowered<'_>, ob: &mut ContractObligation) {
    let Status::Runtime { reason } = &mut ob.status else {
        return;
    };
    if !reason.starts_with(crate::vir::vc::LOOP_MODEL) {
        return;
    }
    if let Some(input) = replay(lw, ob.index) {
        *reason = format!(
            "reference evaluator reproduced this @ensures failure with {input}; \
             the runtime check stays"
        );
    }
}

fn replay(lw: &Lowered<'_>, index: usize) -> Option<String> {
    let f = &lw.vir;
    if lw.decl.params.len() > 3 {
        return None;
    };
    // Without all callees an earlier contract failure could be missed.
    let mut calls = Default::default();
    crate::vir::eval::callees(f.body.as_ref().ok()?, &mut calls);
    if !calls.is_empty() || f.abstracted.is_some() {
        return None;
    }
    let mut eval = Evaluator::new(std::slice::from_ref(f)).with_fuel(1024);
    let target = Outcome::Contract(format!("{} @ensures[{index}]", f.name));
    let params = &lw.decl.params;
    if params
        .iter()
        .all(|p| matches!(p.ty, TypeExpr::Primitive(_)))
    {
        return replay_scalars(lw, &mut eval, target);
    }
    if params.len() == 2 {
        return replay_indexed(lw, &mut eval, target);
    }
    if params.len() == 3 {
        return replay_range(lw, &mut eval, target);
    }
    let [param] = params.as_slice() else {
        return None;
    };
    let mut fails = |n, elems: &[Option<Vec<i128>>]| {
        eval.run_with_elems(&f.name, &[Value::Int(n)], elems) == target && !eval.unsure()
    };
    let name = &param.name;
    match &param.ty {
        TypeExpr::Slice(elem) if matches!(**elem, TypeExpr::Primitive(PrimitiveType::U8)) => {
            // Empty, repeated bytes and a single changed byte in a short digit string.
            let mut breaks = |bytes: &[u8]| {
                let elements = bytes.iter().copied().map(i128::from).collect();
                fails(bytes.len() as i128, &[Some(elements)])
            };
            if breaks(&[]) {
                return Some(format!("{name}=[]"));
            }
            for len in 1..=8 {
                let mut bytes = vec![b'0'; len];
                for b in [b'0', b'1', b'9', 0, 255] {
                    bytes.fill(b);
                    if breaks(&bytes) {
                        return Some(format!("{name}={bytes:?}"));
                    }
                }
                bytes.fill(b'0');
                for pos in 0..len {
                    for b in [b'1', b'8', b'9'] {
                        bytes[pos] = b;
                        if breaks(&bytes) {
                            return Some(format!("{name}={bytes:?}"));
                        }
                    }
                    bytes[pos] = b'0';
                }
            }
        }
        _ => {}
    }
    None
}

/// Enumerate a small Cartesian product in declaration order. Each argument
/// has its own machine range; the last argument varies fastest.
fn replay_scalars(lw: &Lowered<'_>, eval: &mut Evaluator<'_>, target: Outcome) -> Option<String> {
    let f = &lw.vir;
    let params = &lw.decl.params;
    if f.params.len() != params.len() {
        return None;
    }
    let mut domains = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        if p.index != i || Ty::of(&params[i].ty) != Some(p.var.ty) {
            return None;
        }
        let values = match p.var.ty {
            Ty::Bool => vec![Value::Bool(false), Value::Bool(true)],
            Ty::Int(t) => {
                let candidates: Vec<_> = match params.len() {
                    1 => (0..=16).chain(-8..0).chain([t.min(), t.max()]).collect(),
                    2 => vec![0, 1, 2, 3, 4, 8, 16, -1, -2, -8, t.min(), t.max()],
                    3 => vec![0, 1, 2, 3, -1, t.max()],
                    _ => return None,
                };
                candidates
                    .into_iter()
                    .filter(|x| (t.min()..=t.max()).contains(x))
                    .map(Value::Int)
                    .collect()
            }
            _ => return None,
        };
        domains.push(values);
    }
    // At most 6^3 = 216 executions; an empty parameter list runs once.
    let mut args = vec![Value::Int(0); params.len()];
    for mut index in 0..domains.iter().map(Vec::len).product::<usize>() {
        for (arg, domain) in args.iter_mut().zip(&domains).rev() {
            *arg = domain[index % domain.len()];
            index /= domain.len();
        }
        if eval.run_with_elems(&f.name, &args, &[]) == target && !eval.unsure() {
            if args.is_empty() {
                return Some("no arguments".into());
            }
            let mut input = Vec::new();
            for (p, value) in params.iter().zip(args) {
                let text = match value {
                    Value::Int(x) => x.to_string(),
                    Value::Bool(x) => x.to_string(),
                    _ => return None,
                };
                input.push(format!("{}={text}", p.name));
            }
            return Some(input.join(", "));
        }
    }
    None
}

/// A byte slice and two integer arguments, such as a parser's start and
/// exclusive end. These are guesses only: the evaluator checks the actual
/// preconditions and the exact failing postcondition on every execution.
fn replay_range(lw: &Lowered<'_>, eval: &mut Evaluator<'_>, target: Outcome) -> Option<String> {
    let params = &lw.decl.params;
    let f = &lw.vir;
    let slice = params.iter().position(|p| {
        matches!(&p.ty, TypeExpr::Slice(t) if matches!(**t, TypeExpr::Primitive(PrimitiveType::U8)))
    })?;
    let (lo, hi) = match slice {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    if f.params.len() != 4
        || !f
            .params
            .iter()
            .any(|p| p.index == slice && matches!(p.var.ty, Ty::Elems(_)))
    {
        return None;
    }
    for i in [lo, hi] {
        let ty @ Ty::Int(_) = Ty::of(&params[i].ty)? else {
            return None;
        };
        if !f.params.iter().any(|p| p.index == i && p.var.ty == ty) {
            return None;
        }
    }
    // 9 lengths x 6 ranges x 4 patterns at most. All indices fit even i8.
    for n in 0_usize..=8 {
        for (start, end) in [
            (0, n),
            (1, n),
            (0, 1),
            (n.saturating_sub(1), n),
            (n, n),
            (1, n.saturating_sub(1)),
        ] {
            if start > end || end > n {
                continue;
            }
            let mut args = [Value::Int(n as i128); 3];
            args[lo] = Value::Int(start as i128);
            args[hi] = Value::Int(end as i128);
            for byte in [48, 56, 0, 255] {
                let mut bytes = vec![48; n];
                if start < end {
                    bytes[start] = byte;
                }
                let mut elems = [None, None, None];
                elems[slice] = Some(bytes);
                if eval.run_with_elems(&f.name, &args, &elems) == target && !eval.unsure() {
                    let mut values = [String::new(), String::new(), String::new()];
                    values[lo] = start.to_string();
                    values[hi] = end.to_string();
                    values[slice] = format!("{:?}", elems[slice].as_ref()?);
                    return Some(
                        params
                            .iter()
                            .zip(values)
                            .map(|(p, v)| format!("{}={v}", p.name))
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                }
            }
        }
    }
    None
}

/// Try an index or limit alongside a short byte slice. Slice length and
/// elements share one source position, even when the slice comes second.
fn replay_indexed(lw: &Lowered<'_>, eval: &mut Evaluator<'_>, target: Outcome) -> Option<String> {
    let params = &lw.decl.params;
    let slice = params.iter().position(|p| {
        matches!(&p.ty, TypeExpr::Slice(t) if matches!(**t, TypeExpr::Primitive(PrimitiveType::U8)))
    })?;
    let scalar = 1 - slice;
    let Ty::Int(int) = Ty::of(&params[scalar].ty)? else {
        return None;
    };
    let f = &lw.vir;
    if f.params.len() != 3
        || !f
            .params
            .iter()
            .any(|p| p.index == slice && matches!(p.var.ty, Ty::Elems(_)))
        || !f
            .params
            .iter()
            .any(|p| p.index == scalar && p.var.ty == Ty::Int(int))
    {
        return None;
    }
    // At most 180 executions. Include the one-past-end value for
    // functions accepting a limit. The evaluator checks all preconditions.
    for len in 0_usize..=8 {
        let n = len as i128;
        let mut indices = vec![0, 1, n - 1, n];
        indices.sort_unstable();
        indices.dedup();
        for i in indices {
            if !(int.min()..=int.max()).contains(&i) {
                continue;
            }
            for byte in [0, 1, 48, 56, 255] {
                let mut bytes = vec![48; len];
                if let Some(slot) = bytes.get_mut(i as usize) {
                    *slot = byte;
                } else {
                    bytes.fill(byte);
                }
                let mut args = [Value::Int(i); 2];
                args[slice] = Value::Int(n);
                let mut elems = [None, None];
                elems[slice] = Some(bytes);
                if eval.run_with_elems(&f.name, &args, &elems) == target && !eval.unsure() {
                    let mut values = [i.to_string(), i.to_string()];
                    values[slice] = format!("{:?}", elems[slice].as_ref()?);
                    return Some(format!(
                        "{}={}, {}={}",
                        params[0].name, values[0], params[1].name, values[1]
                    ));
                }
            }
        }
    }
    None
}
