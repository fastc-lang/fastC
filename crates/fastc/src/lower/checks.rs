//! Runtime check insertion for safety

use super::{CBinOp, CExpr, CStmt, CType};

/// Insert a bounds check: `if (index >= len) fc_trap();`, and for a
/// signed index `if (index < 0 || (uint64_t)index >= len) fc_trap();`
/// (compared unsigned and at 64 bits, so neither the sign nor a
/// truncation to a 32-bit `size_t` can hide an index out of range).
pub fn bounds_check(index: CExpr, len: CExpr, signed_index: bool) -> CStmt {
    let past_end = CExpr::Binary {
        op: CBinOp::Ge,
        lhs: Box::new(if signed_index {
            CExpr::Cast {
                ty: CType::UInt64,
                expr: Box::new(index.clone()),
            }
        } else {
            index.clone()
        }),
        rhs: Box::new(len),
    };
    let cond = if signed_index {
        CExpr::Binary {
            op: CBinOp::Or,
            lhs: Box::new(CExpr::Binary {
                op: CBinOp::Lt,
                lhs: Box::new(index),
                rhs: Box::new(CExpr::IntLit("0".to_string())),
            }),
            rhs: Box::new(past_end),
        }
    } else {
        past_end
    };
    CStmt::If {
        cond,
        then: vec![CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_trap".to_string())),
            args: vec![],
        })],
        else_: None,
    }
}

/// Insert a null check
#[allow(dead_code)]
pub fn null_check(ptr: CExpr) -> CStmt {
    CStmt::If {
        cond: CExpr::Binary {
            op: CBinOp::Eq,
            lhs: Box::new(ptr),
            rhs: Box::new(CExpr::Ident("NULL".to_string())),
        },
        then: vec![CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_trap".to_string())),
            args: vec![],
        })],
        else_: None,
    }
}

/// Insert an overflow check using __builtin_add_overflow (signed, and
/// since 1.6 unsigned: RFC 0033)
pub fn overflow_check_add(lhs: CExpr, rhs: CExpr, result_var: &str, ty: CType) -> (CStmt, CStmt) {
    overflow_check_with_builtin("__builtin_add_overflow", lhs, rhs, result_var, ty)
}

/// Insert an overflow check using __builtin_sub_overflow
pub fn overflow_check_sub(lhs: CExpr, rhs: CExpr, result_var: &str, ty: CType) -> (CStmt, CStmt) {
    overflow_check_with_builtin("__builtin_sub_overflow", lhs, rhs, result_var, ty)
}

/// Insert an overflow check using __builtin_mul_overflow
pub fn overflow_check_mul(lhs: CExpr, rhs: CExpr, result_var: &str, ty: CType) -> (CStmt, CStmt) {
    overflow_check_with_builtin("__builtin_mul_overflow", lhs, rhs, result_var, ty)
}

/// Helper for overflow checks with builtin functions
fn overflow_check_with_builtin(
    builtin: &str,
    lhs: CExpr,
    rhs: CExpr,
    result_var: &str,
    ty: CType,
) -> (CStmt, CStmt) {
    let decl = CStmt::VarDecl {
        name: result_var.to_string(),
        ty,
        init: None,
    };

    let check = CStmt::If {
        cond: CExpr::Call {
            func: Box::new(CExpr::Ident(builtin.to_string())),
            args: vec![
                lhs,
                rhs,
                CExpr::AddrOf(Box::new(CExpr::Ident(result_var.to_string()))),
            ],
        },
        then: vec![CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_trap".to_string())),
            args: vec![],
        })],
        else_: None,
    };

    (decl, check)
}

/// Insert a division by zero check
pub fn div_zero_check(divisor: CExpr) -> CStmt {
    CStmt::If {
        cond: CExpr::Binary {
            op: CBinOp::Eq,
            lhs: Box::new(divisor),
            rhs: Box::new(CExpr::IntLit("0".to_string())),
        },
        then: vec![CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_trap".to_string())),
            args: vec![],
        })],
        else_: None,
    }
}

/// `if (cond) { fc_trap(); }`
pub fn trap_if(cond: CExpr) -> CStmt {
    CStmt::If {
        cond,
        then: vec![CStmt::Expr(CExpr::Call {
            func: Box::new(CExpr::Ident("fc_trap".to_string())),
            args: vec![],
        })],
        else_: None,
    }
}

/// Signed division overflow: `if ((a == MIN) && (b == -1)) fc_trap();`.
/// `MIN / -1` doesn't fit the type (and is undefined in C at `int` width
/// and above), nor, in C, does `MIN % -1`.
pub fn div_overflow_check(dividend: CExpr, divisor: CExpr, min: CExpr) -> CStmt {
    let eq = |l: CExpr, r: CExpr| CExpr::Binary {
        op: CBinOp::Eq,
        lhs: Box::new(l),
        rhs: Box::new(r),
    };
    trap_if(CExpr::Binary {
        op: CBinOp::And,
        lhs: Box::new(eq(dividend, min)),
        rhs: Box::new(eq(
            divisor,
            CExpr::Unary {
                op: super::CUnaryOp::Neg,
                operand: Box::new(CExpr::IntLit("1".to_string())),
            },
        )),
    })
}

/// A float `x` converted to the integer type `to` must fit once truncated
/// toward zero (RFC 0020): `if (!((x > LO) && (x < HI))) fc_trap();`, with
/// bounds exactly representable in `from`
/// ([`crate::discharge::bv::float_to_int_range`]). A NaN fails both
/// comparisons, so it traps. `size_t` and `ptrdiff_t` bounds come from
/// `SIZE_MAX` / `PTRDIFF_MIN` (`ptrdiff_t` conservatively from `MIN`
/// itself).
pub fn float_to_int_check(x: CExpr, from: &CType, to: &CType) -> CStmt {
    let single = matches!(from, CType::Float | CType::FloatIeee);
    let float_ty = if single { CType::Float } else { CType::Double };
    let lit = |v: f64| {
        let text = format!("{:.1}", v);
        CExpr::FloatLit(if single { format!("{}f", text) } else { text })
    };
    let macro_bound = |name: &str| CExpr::Cast {
        ty: float_ty.clone(),
        expr: Box::new(CExpr::Ident(name.to_string())),
    };
    let int = |bits: u32, signed: bool| crate::vir::IntTy::new(bits, signed);
    let (lo, lo_inclusive, hi) = match to {
        CType::SizeT => (
            lit(-1.0),
            false,
            CExpr::Binary {
                op: CBinOp::Add,
                lhs: Box::new(macro_bound("SIZE_MAX")),
                rhs: Box::new(lit(1.0)),
            },
        ),
        CType::PtrDiffT => (
            macro_bound("PTRDIFF_MIN"),
            true,
            CExpr::Unary {
                op: super::CUnaryOp::Neg,
                operand: Box::new(macro_bound("PTRDIFF_MIN")),
            },
        ),
        _ => {
            let t = match to {
                CType::Int8 => int(8, true),
                CType::Int16 => int(16, true),
                CType::Int32 => int(32, true),
                CType::Int64 => int(64, true),
                CType::UInt8 => int(8, false),
                CType::UInt16 => int(16, false),
                CType::UInt32 => int(32, false),
                _ => int(64, false),
            };
            let (lo, inclusive, hi) =
                crate::discharge::bv::float_to_int_range(if single { 32 } else { 64 }, t);
            (lit(lo), inclusive, lit(hi))
        }
    };
    let in_range = CExpr::Binary {
        op: CBinOp::And,
        lhs: Box::new(CExpr::Binary {
            op: if lo_inclusive { CBinOp::Ge } else { CBinOp::Gt },
            lhs: Box::new(x.clone()),
            rhs: Box::new(lo),
        }),
        rhs: Box::new(CExpr::Binary {
            op: CBinOp::Lt,
            lhs: Box::new(x),
            rhs: Box::new(hi),
        }),
    };
    trap_if(CExpr::Unary {
        op: super::CUnaryOp::Not,
        operand: Box::new(in_range),
    })
}
