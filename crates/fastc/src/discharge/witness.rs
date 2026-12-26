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
