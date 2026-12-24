//! Lowering of sum types and `match` (RFC 0011, since 1.6).
//!
//! An enum whose variants carry data becomes a tagged union:
//!
//! ```c
//! typedef enum fc_tag_Expr { fc_tag_Expr_Num, fc_tag_Expr_Add } fc_tag_Expr;
//! typedef struct Expr {
//!     fc_tag_Expr tag;
//!     union {
//!         struct { int64_t _0; } Num;
//!         struct { size_t _0; size_t _1; } Add;
//!     } as;
//! } Expr;
//! Expr Expr_Num(int64_t _0) { return ((Expr){ .tag = fc_tag_Expr_Num, .as.Num._0 = _0 }); }
//! ```
//!
//! (`fc_` names belong to the compiler, so the tag names can't collide
//! with a user's.) A `match` evaluates its scrutinee once into a
//! temporary and becomes an `if` / `else if` chain on the tag, so
//! `break` / `continue` in an arm still mean the enclosing loop. An enum
//! without payloads keeps its plain C `enum`; matching it compares the
//! value with each variant's constant.

use super::*;

/// What lowering knows about an enum.
#[derive(Debug, Clone)]
pub(super) struct EnumInfo {
    /// Does any variant carry data (a tagged union rather than a C enum)?
    pub(super) data: bool,
    /// The C name of the tag enum (`fc_tag_E`); the enum itself for a
    /// unit enum.
    pub(super) tag_type: String,
    pub(super) variants: Vec<VariantInfo>,
}

#[derive(Debug, Clone)]
pub(super) struct VariantInfo {
    /// The C constant of the variant's tag (`fc_tag_E_V`, or `E_V` for a
    /// unit enum).
    pub(super) tag_const: String,
    /// The union member holding the payload.
    pub(super) member: String,
    /// Payload types; `None` for a variant without data.
    pub(super) payload: Option<Vec<CType>>,
    /// The constructor function's C name (data enums only).
    pub(super) ctor: String,
}

impl Lower {
    /// Record every enum of `items` (pre-pass, before any body is
    /// lowered): its C layout, and each constructor's signature so calls
    /// to it are typed like calls to any function.
    pub(super) fn collect_enums(&mut self, items: &[ast::Item]) {
        for item in items {
            match item {
                ast::Item::Enum(e) => self.register_enum(e),
                ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        self.module_path.push(m.name.clone());
                        self.collect_enums(body);
                        self.module_path.pop();
                    }
                }
                _ => {}
            }
        }
    }

    fn register_enum(&mut self, e: &ast::EnumDecl) {
        let mangled = self.mangle_name(&e.name);
        let c_name = c_global_name(&mangled);
        let data = e.variants.iter().any(|v| v.fields.is_some());
        let tag_type = if data {
            format!("fc_tag_{}", c_name)
        } else {
            c_name.clone()
        };
        let mut variants = Vec::with_capacity(e.variants.len());
        for (idx, v) in e.variants.iter().enumerate() {
            let fastc = format!("{}_{}", mangled, v.name);
            let ctor = c_global_name(&fastc);
            let tag_const = if data {
                format!("{}_{}", tag_type, v.name)
            } else {
                ctor.clone()
            };
            let payload = v
                .fields
                .as_ref()
                .map(|f| f.iter().map(|t| self.lower_type(t)).collect::<Vec<_>>());
            if data {
                self.fn_return_types
                    .insert(ctor.clone(), CType::Named(c_name.clone()));
                self.fn_param_types
                    .insert(ctor.clone(), payload.clone().unwrap_or_default());
                if payload.is_none() {
                    self.unit_ctors.insert(ctor.clone());
                }
            }
            self.variant_index.insert(fastc, (c_name.clone(), idx));
            variants.push(VariantInfo {
                tag_const,
                member: c_field_name(&v.name),
                payload,
                ctor,
            });
        }
        self.enum_info.insert(
            c_name,
            EnumInfo {
                data,
                tag_type,
                variants,
            },
        );
    }

    /// The enum (C name) and index of the variant a (canonical,
    /// `::`-qualified) name refers to.
    pub(super) fn variant_of(&self, name: &str) -> Option<(String, usize)> {
        self.variant_index.get(&name.replace("::", "__")).cloned()
    }

    /// The type definitions and constructor functions of an enum with
    /// payloads.
    pub(super) fn lower_data_enum(&mut self, e: &ast::EnumDecl, c_file: &mut CFile) {
        let c_name = c_global_name(&self.mangle_name(&e.name));
        let Some(info) = self.enum_info.get(&c_name).cloned() else {
            return;
        };
        c_file.type_defs.push(CDecl::Enum {
            name: info.tag_type.clone(),
            variants: info.variants.iter().map(|v| v.tag_const.clone()).collect(),
        });
        c_file.type_defs.push(CDecl::TaggedUnion {
            name: c_name.clone(),
            tag_type: info.tag_type.clone(),
            members: info
                .variants
                .iter()
                .filter_map(|v| Some((v.member.clone(), v.payload.clone()?)))
                .filter(|(_, p)| !p.is_empty())
                .collect(),
        });
        for v in &info.variants {
            let payload = v.payload.clone().unwrap_or_default();
            let mut fields = vec![("tag".to_string(), CExpr::Ident(v.tag_const.clone()))];
            let mut params = Vec::with_capacity(payload.len());
            for (i, ty) in payload.into_iter().enumerate() {
                let p = format!("_{}", i);
                fields.push((format!("as.{}.{}", v.member, p), CExpr::Ident(p.clone())));
                params.push(CParam { name: p, ty });
            }
            c_file.fn_defs.push(CFnDef {
                name: v.ctor.clone(),
                params,
                return_type: CType::Named(c_name.clone()),
                body: vec![CStmt::Return(Some(CExpr::Compound {
                    ty: CType::Named(c_name.clone()),
                    fields,
                }))],
                source_line: None,
                source_file: None,
                // A generated helper: `static`, so two libraries that
                // define the same enum don't collide (#307).
                exported: false,
                checked_entry: Vec::new(),
            });
        }
    }

    /// `is(e, E_V)`: a comparison of the tag (or, for a unit enum, of the
    /// value) with the variant's constant.
    pub(super) fn lower_is_variant(
        &mut self,
        value: &ast::Expr,
        variant: &str,
        pre_stmts: &mut Vec<CStmt>,
    ) -> CExpr {
        let ty = self.infer_expr_type(value);
        let c_value = self.lower_expr_expecting(value, &ty, pre_stmts);
        let c_value = match ty {
            CType::Ptr(_) | CType::ConstPtr(_) => CExpr::Deref(Box::new(c_value)),
            _ => c_value,
        };
        let Some((enum_c, idx)) = self.variant_of(variant) else {
            return CExpr::BoolLit(false);
        };
        let info = &self.enum_info[&enum_c];
        let tag_const = info.variants[idx].tag_const.clone();
        let lhs = if info.data {
            CExpr::Field {
                base: Box::new(CExpr::Paren(Box::new(c_value))),
                field: "tag".to_string(),
            }
        } else {
            CExpr::Paren(Box::new(c_value))
        };
        CExpr::Binary {
            op: CBinOp::Eq,
            lhs: Box::new(lhs),
            rhs: Box::new(CExpr::Ident(tag_const)),
        }
    }

    /// A `match` (or `if let` with a variant pattern).
    pub(super) fn lower_match(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
    ) -> Vec<CStmt> {
        let mut pre_stmts = Vec::new();
        let scr_ty = self.infer_expr_type(scrutinee);
        let c_expr = self.lower_expr_expecting(scrutinee, &scr_ty, &mut pre_stmts);
        // Through a reference: the value it points to (RFC 0011 binds by
        // value).
        let (value_ty, c_value) = match scr_ty {
            CType::Ptr(inner) | CType::ConstPtr(inner) => (*inner, CExpr::Deref(Box::new(c_expr))),
            other => (other, c_expr),
        };
        let enum_c = match &value_ty {
            CType::Named(n) => n.clone(),
            _ => String::new(),
        };
        let info = self.enum_info.get(&enum_c).cloned();
        let tmp = self.fresh_temp();
        pre_stmts.push(CStmt::VarDecl {
            name: tmp.clone(),
            ty: value_ty.clone(),
            init: Some(c_value),
        });

        // Each arm: its condition (`None` for `_` / the last arm of an
        // exhaustive match) and its statements.
        let mut lowered: Vec<(Option<CExpr>, Vec<CStmt>)> = Vec::with_capacity(arms.len());
        for arm in arms {
            // Binders are typed only inside their arm: a name reused by
            // another arm, or one an arm shadows, keeps its own type.
            let saved_types = self.var_types.clone();
            let mut stmts = Vec::new();
            let mut cond = None;
            if let ast::PatternKind::Variant { name, binders } = &arm.pattern.kind
                && let Some(info) = &info
                && let Some((owner, idx)) = self.variant_of(name)
                && owner == enum_c
            {
                let v = &info.variants[idx];
                let subject = if info.data {
                    CExpr::Field {
                        base: Box::new(CExpr::Ident(tmp.clone())),
                        field: "tag".to_string(),
                    }
                } else {
                    CExpr::Ident(tmp.clone())
                };
                cond = Some(CExpr::Binary {
                    op: CBinOp::Eq,
                    lhs: Box::new(subject),
                    rhs: Box::new(CExpr::Ident(v.tag_const.clone())),
                });
                if let (Some(binders), Some(payload)) = (binders, &v.payload) {
                    for (i, (b, ty)) in binders.iter().zip(payload).enumerate() {
                        if b == "_" {
                            continue;
                        }
                        self.var_types.insert(b.clone(), ty.clone());
                        stmts.push(CStmt::VarDecl {
                            name: c_local_name(b),
                            ty: ty.clone(),
                            init: Some(CExpr::Field {
                                base: Box::new(CExpr::Field {
                                    base: Box::new(CExpr::Field {
                                        base: Box::new(CExpr::Ident(tmp.clone())),
                                        field: "as".to_string(),
                                    }),
                                    field: v.member.clone(),
                                }),
                                field: format!("_{}", i),
                            }),
                        });
                    }
                }
            }
            // A `let` in the arm that reuses a binder's name is a new
            // variable: give the body its own C block.
            let bound = arm.pattern.kind.bound_names();
            let redeclares = arm.body.stmts.iter().any(|s| {
                matches!(s, ast::Stmt::Let { name, .. } | ast::Stmt::GhostLet { name, .. }
                    if bound.contains(&name.as_str()))
            });
            let body = self.lower_block(&arm.body);
            if redeclares {
                stmts.push(CStmt::Block(body));
            } else {
                stmts.extend(body);
            }
            self.var_types = saved_types;
            lowered.push((cond, stmts));
        }

        // An exhaustive match's last arm runs for whatever is left: the
        // type checker proved it is exactly that arm's variant.
        let exhaustive = arms
            .last()
            .is_some_and(|a| matches!(a.pattern.kind, ast::PatternKind::Wildcard))
            || self.covers_all(arms, info.as_ref(), &enum_c);
        if exhaustive && let Some(last) = lowered.last_mut() {
            last.0 = None;
        }
        let mut chain: Option<Vec<CStmt>> = None;
        for (cond, stmts) in lowered.into_iter().rev() {
            chain = Some(match cond {
                None => stmts,
                Some(c) => vec![CStmt::If {
                    cond: c,
                    then: stmts,
                    else_: chain,
                }],
            });
        }
        pre_stmts.push(CStmt::Block(chain.unwrap_or_default()));
        pre_stmts
    }

    /// Do `arms` name every variant of the enum (an exhaustive match
    /// without `_`)?
    fn covers_all(&self, arms: &[ast::MatchArm], info: Option<&EnumInfo>, enum_c: &str) -> bool {
        let Some(info) = info else {
            return false;
        };
        let mut seen = vec![false; info.variants.len()];
        for arm in arms {
            if let ast::PatternKind::Variant { name, .. } = &arm.pattern.kind
                && let Some((owner, idx)) = self.variant_of(name)
                && owner == enum_c
            {
                seen[idx] = true;
            }
        }
        seen.iter().all(|s| *s)
    }
}
