//! Bounded diagnostic replay for loop postconditions (#431).
//! Never change proof status, solver evidence or the generated checks.
use super::{ContractObligation, Lowered, Status};
use crate::ast::{PrimitiveType, TypeExpr};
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
    if !(1..=2).contains(&lw.decl.params.len()) {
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
    if let [left, right] = lw.decl.params.as_slice() {
        if matches!(left.ty, TypeExpr::Slice(_)) || matches!(right.ty, TypeExpr::Slice(_)) {
            return replay_indexed(lw, &mut eval, target);
        }
        let [x, y] = f.params.as_slice() else {
            return None;
        };
        if (x.index, y.index) != (0, 1)
            || !matches!(left.ty, TypeExpr::Primitive(_))
            || !matches!(right.ty, TypeExpr::Primitive(_))
        {
            return None;
        }
        let (crate::vir::Ty::Int(tx), crate::vir::Ty::Int(ty)) = (x.var.ty, y.var.ty) else {
            return None;
        };
        // At most 12 × 12 runs. Check each argument against its own
        // machine range before passing it to the mathematical evaluator.
        let candidates = |min: i128, max: i128| {
            [0, 1, 2, 3, 4, 8, 16, -1, -2, -8, min, max]
                .into_iter()
                .filter(move |v| (min..=max).contains(v))
        };
        for a in candidates(tx.min(), tx.max()) {
            for b in candidates(ty.min(), ty.max()) {
                if eval.run_with_elems(&f.name, &[Value::Int(a), Value::Int(b)], &[]) == target
                    && !eval.unsure()
                {
                    return Some(format!("{}={a}, {}={b}", left.name, right.name));
                }
            }
        }
        return None;
    }
    let param = &lw.decl.params[0];
    let mut fails = |n, elems: &[Option<Vec<i128>>]| {
        eval.run_with_elems(&f.name, &[Value::Int(n)], elems) == target && !eval.unsure()
    };
    let name = &param.name;
    match &param.ty {
        TypeExpr::Primitive(_) => {
            let [p] = f.params.as_slice() else {
                return None;
            };
            let crate::vir::Ty::Int(t) = p.var.ty else {
                return None;
            };
            for n in (0..=16).chain(-8..0).chain([t.min(), t.max()]) {
                if (t.min()..=t.max()).contains(&n) && fails(n, &[]) {
                    return Some(format!("{name}={n}"));
                }
            }
        }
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

/// Try an index or limit alongside a short byte slice. Slice length and
/// elements share one source position, even when the slice comes second.
fn replay_indexed(lw: &Lowered<'_>, eval: &mut Evaluator<'_>, target: Outcome) -> Option<String> {
    use crate::vir::Ty;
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
