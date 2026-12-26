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
    let [param] = lw.decl.params.as_slice() else {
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
