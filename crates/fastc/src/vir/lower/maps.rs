//! Local integer-key maps (#333). Like Vec length, this models the trusted
//! prelude's implementation on normal return. Integer equality is reflexive
//! and hashing stable; arbitrary user Hash/Eq implementations need not be.
//! Keep one key's membership in ordinary VIR variables so branches join and
//! loops havoc the facts together with the length.
use super::*;

#[derive(Debug, Clone, Copy)]
pub(crate) enum MapOp {
    New(IntTy),
    Count,
    Empty,
    Has,
    Lookup,
    Put,
    Drop,
    TryInsert,
    Entry,
    RemoveWith,
    GetMut,
    Release,
}

impl MapOp {
    pub(crate) fn of(f: &FnDecl) -> Option<Self> {
        if f.span.start < crate::diag::files::PRELUDE_BASE || !f.generics.is_empty() {
            return None;
        }
        let name = f.name.strip_prefix("hashmap__")?;
        let integer = |k: &str| {
            matches!(
                k,
                "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize"
            )
        };
        let types = |s: &str| {
            name.strip_prefix(s)
                .and_then(|r| r.strip_prefix('_'))
                .and_then(|r| r.split_once('_'))
                .filter(|(k, _)| integer(k))
        };
        let is = |s: &str| types(s).is_some();
        if is("new_map") || is("seeded_map") || is("with_cap_map") || is("random_map") {
            let key = &f.params.get(usize::from(is("random_map")))?.ty;
            return match Ty::of(key) {
                Some(Ty::Int(t)) => Some(Self::New(t)),
                _ => None,
            };
        }
        // Callbacks receive only integers or a borrow of the stored
        // integer. They cannot reach a key variable via the payload.
        for (name, op) in [
            ("entry", Self::Entry),
            ("remove_with", Self::RemoveWith),
            ("get_mut", Self::GetMut),
        ] {
            if types(name).is_some_and(|(_, v)| integer(v)) {
                return Some(op);
            }
        }
        [
            ("count_map", Self::Count),
            ("empty_map", Self::Empty),
            ("has_key", Self::Has),
            ("lookup", Self::Lookup),
            ("put", Self::Put),
            ("try_insert", Self::TryInsert),
            ("drop_key", Self::Drop),
            ("release_map", Self::Release),
        ]
        .into_iter()
        .find_map(|(name, op)| is(name).then_some(op))
    }
}

pub(super) fn constructor(e: &ast::Expr, ctx: Option<&Ctx<'_>>) -> Option<(String, IntTy)> {
    let ast::Expr::Call { callee, .. } = strip_parens(e) else {
        return None;
    };
    let name = callee_name(callee)?;
    match ctx?.map_fns.get(&name)? {
        MapOp::New(t) => Some((name, *t)),
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct LocalMap {
    key: Var,
    known: Var,
    present: Var,
}

fn set(var: &Var, value: Expr) -> Stmt {
    Stmt::Assign {
        var: var.clone(),
        value,
    }
}

fn choose(cond: Expr, yes: Expr, no: Expr) -> Expr {
    Expr::Ite {
        cond: Box::new(cond),
        then_: Box::new(yes),
        else_: Box::new(no),
    }
}

impl Lowerer<'_> {
    pub(super) fn init_map(&mut self, name: &str, t: IntTy, out: &mut Vec<Stmt>) {
        let len = self.fresh(&format!("{name}.len"), Ty::Int(IntTy::USIZE));
        let map = LocalMap {
            key: self.fresh("map/key", Ty::Int(t)),
            known: self.fresh("map/known", Ty::Bool),
            present: self.fresh("map/present", Ty::Bool),
        };
        out.push(set(&len, Expr::Int(0, IntTy::USIZE)));
        out.push(set(&map.key, Expr::Int(0, t)));
        out.push(set(&map.known, Expr::Bool(false)));
        out.push(set(&map.present, Expr::Bool(false)));
        self.local_lens.insert(name.into(), len);
        self.maps.insert(name.into(), map);
    }

    pub(super) fn map_call(
        &mut self,
        op: MapOp,
        args: &[ast::Expr],
        values: &[Option<Expr>],
        dest: Option<&Var>,
        at: usize,
    ) {
        let Some((name, _)) = args.first().and_then(address_of_local) else {
            return;
        };
        let Some(map) = self.maps.get(name).cloned() else {
            return;
        };
        let len = self.local_lens[name].clone();
        let size = IntTy::USIZE;
        let empty = Expr::Cmp(
            CmpOp::Eq,
            Box::new(Expr::Var(len.clone())),
            Box::new(Expr::Int(0, size)),
        );
        let mut out = Vec::new();
        let result = match op {
            MapOp::New(_) => return,
            MapOp::Release => {
                self.lifted
                    .as_mut()
                    .expect("lifting")
                    .push(set(&len, Expr::Int(0, size)));
                return;
            }
            MapOp::Count => Expr::Var(len),
            MapOp::Empty => empty,
            MapOp::Has
            | MapOp::Lookup
            | MapOp::Put
            | MapOp::Drop
            | MapOp::Entry
            | MapOp::RemoveWith
            | MapOp::GetMut
            | MapOp::TryInsert => {
                // A later argument could change a variable used by the key.
                // In that case forget the key, retaining only the size delta.
                let put = matches!(op, MapOp::Put | MapOp::Entry | MapOp::TryInsert);
                let key = if put {
                    values
                        .get(1)
                        .cloned()
                        .flatten()
                        .filter(|_| args[1..].iter().all(|a| self.inert(a)))
                } else {
                    args.get(1)
                        .and_then(address_of_local)
                        .and_then(|(n, _)| match self.lookup(n) {
                            Some(Binding::Val(v)) => Some(Expr::Var(v.clone())),
                            _ => None,
                        })
                }
                .filter(|k| k.ty() == map.key.ty);
                // A different key in a nonempty table may or may not be present.
                let mut membership = Expr::Var(self.havoc(Ty::Bool, at, &mut out));
                if let Some(k) = &key {
                    let same = Expr::Cmp(
                        CmpOp::Eq,
                        Box::new(k.clone()),
                        Box::new(Expr::Var(map.key.clone())),
                    );
                    // If the remembered key is the sole entry, every
                    // different key is absent as well.
                    let one = Expr::Cmp(
                        CmpOp::Eq,
                        Box::new(Expr::Var(len.clone())),
                        Box::new(Expr::Int(1, size)),
                    );
                    let sole = Expr::And(Box::new(Expr::Var(map.present.clone())), Box::new(one));
                    let exact = Expr::And(
                        Box::new(Expr::Var(map.known.clone())),
                        Box::new(Expr::Or(Box::new(same.clone()), Box::new(sole))),
                    );
                    let present =
                        Expr::And(Box::new(same), Box::new(Expr::Var(map.present.clone())));
                    membership = choose(exact, present, membership);
                }
                let hit = self.fresh("map/hit", Ty::Bool);
                out.push(set(&hit, choose(empty, Expr::Bool(false), membership)));
                if put || matches!(op, MapOp::Drop | MapOp::RemoveWith) {
                    let mut updates = Vec::new();
                    let delta = if put { ArithOp::Add } else { ArithOp::Sub };
                    let changed = Expr::Wrap(
                        delta,
                        Box::new(Expr::Var(len.clone())),
                        Box::new(Expr::Int(1, size)),
                        size,
                    );
                    // put inserts on a miss; drop_key vacates on a hit.
                    let found = Expr::Var(hit.clone());
                    let change = if put {
                        Expr::Not(Box::new(found))
                    } else {
                        found
                    };
                    updates.push(set(&len, choose(change, changed, Expr::Var(len.clone()))));
                    updates.push(set(&map.known, Expr::Bool(key.is_some())));
                    if let Some(k) = key {
                        updates.push(set(&map.key, k));
                    }
                    updates.push(set(&map.present, Expr::Bool(put)));
                    if matches!(op, MapOp::TryInsert) {
                        // The call's `ok` tag is unconstrained. Allocation
                        // failure exits before touching the old table.
                        let ok = dest
                            .filter(|v| v.ty == Ty::Bool)
                            .cloned()
                            .unwrap_or_else(|| self.havoc(Ty::Bool, at, &mut out));
                        out.push(Stmt::If {
                            cond: Expr::Var(ok),
                            then_: updates,
                            else_: vec![],
                        });
                        self.lifted.as_mut().expect("lifting").extend(out);
                        return;
                    }
                    out.extend(updates);
                }
                // entry and remove_with probe again after the change.
                // Other results (`some` or `true`) report the original hit.
                match op {
                    MapOp::Entry | MapOp::RemoveWith => Expr::Var(map.present),
                    _ => Expr::Var(hit),
                }
            }
        };
        if let Some(d) = dest.filter(|d| d.ty == result.ty()) {
            out.push(set(d, result));
        }
        self.lifted.as_mut().expect("lifting").extend(out);
    }
}
