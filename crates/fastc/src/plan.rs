//! Approved work orders and their scoped acceptance gate (#263).
use crate::{
    ast::{File, Item, UseItems},
    diag::{CompileError, files::SourceFiles},
    specfile, specgate,
    trust_surface::TrustSurface,
    verify::VerifyLevel,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One claimable spec function, including all of its implementations.
#[derive(Serialize)]
pub struct Order {
    id: String,
    spec_file: String,
    approved_hash: String,
    source: String,
    dependencies: BTreeSet<String>,
    files: BTreeSet<String>,
    implementations: Vec<String>,
    estimated_clauses: usize,
    gate: String,
    status: &'static str,
    #[serde(skip)]
    failure: Option<String>,
}

impl Order {
    /// Render a human summary or a quoted issue creation command.
    pub fn line(&self, grite: bool) -> String {
        let details = format!(
            "{} | {} | files {} | dependencies {} | {} clauses | {}",
            self.status,
            self.approved_hash,
            self.files.iter().cloned().collect::<Vec<_>>().join(", "),
            if self.dependencies.is_empty() {
                "none".to_string()
            } else {
                self.dependencies
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            self.estimated_clauses,
            self.gate
        );
        if grite {
            format!(
                "grite issue create --label fastc --title 'Implement {}' --body '{}'",
                self.id,
                details.replace('\'', "'\"'\"'")
            )
        } else {
            format!("{}  {details}", self.id)
        }
    }

    /// Whether the requested checks passed.
    pub fn done(&self) -> bool {
        self.status == "done"
    }
}

struct Implementation {
    spec: String,
    file: String,
    stub: bool,
}

fn index(
    items: &[Item],
    prefix: &str,
    out: &mut BTreeMap<String, Implementation>,
    files: &SourceFiles,
    root: &Path,
    entry: &Path,
) {
    for item in items {
        match item {
            Item::Fn(f) if !f.is_test => {
                if let Some(i) = &f.implements {
                    let file = files
                        .locate(f.span.start)
                        .map_or(entry, |s| Path::new(&s.path));
                    out.insert(
                        format!("{prefix}{}", f.name),
                        Implementation {
                            spec: i.path.join("::"),
                            file: specfile::relative(root, file),
                            stub: f.is_stub(),
                        },
                    );
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    index(
                        body,
                        &format!("{prefix}{}::", m.name),
                        out,
                        files,
                        root,
                        entry,
                    )
                }
            }
            _ => {}
        }
    }
}

// Retain shared declarations for name and type resolution. Drop unrelated
// functions before binding specs, type checking, discharge and lowering.
fn select(items: &mut Vec<Item>, prefix: &str, keep: &BTreeSet<String>, graph: &TrustSurface) {
    items.retain_mut(|item| match item {
        Item::Fn(f) => keep.contains(&format!("{prefix}{}", f.name)),
        Item::Mod(m) => {
            if let Some(body) = &mut m.body {
                select(body, &format!("{prefix}{}::", m.name), keep, graph)
            }
            true
        }
        // Removing a sibling function must also remove explicit imports
        // of it. Preserve type, constant, module and glob imports.
        Item::Use(u) => {
            let module = u.path.join("::");
            let needed = |name: &String| {
                let path = format!("{module}::{name}");
                keep.contains(&path) || !graph.functions.contains_key(&path)
            };
            match &mut u.items {
                UseItems::Single(name) => needed(name),
                UseItems::Multiple(names) => {
                    names.retain(needed);
                    !names.is_empty()
                }
                _ => true,
            }
        }
        _ => true,
    });
}

struct Project<'a> {
    ast: File,
    source: String,
    files: SourceFiles,
    specs: specfile::SpecSet,
    entry: &'a Path,
    ctx: crate::BuildContext,
    graph: TrustSurface,
    bindings: BTreeMap<String, Implementation>,
}

impl Project<'_> {
    fn scope(&self, order: &mut Order) -> BTreeSet<String> {
        let mut todo = order.implementations.clone();
        for (name, f) in &self.graph.functions {
            if f.is_test && f.calls.iter().any(|c| order.implementations.contains(c)) {
                todo.push(name.clone());
            }
        }
        let mut keep = BTreeSet::new();
        while let Some(name) = todo.pop() {
            if !keep.insert(name.clone()) {
                continue;
            }
            if let Some(b) = self.bindings.get(&name)
                && b.spec != order.id
            {
                order.dependencies.insert(b.spec.clone());
            }
            if let Some(f) = self.graph.functions.get(&name) {
                todo.extend(f.calls.iter().cloned())
            }
        }
        keep
    }

    fn check(&self, keep: &BTreeSet<String>, run: bool) -> Result<(), String> {
        // The test build replaces main with its runner. Never accept a
        // proof of a function that would be stripped before discharge.
        if keep.contains("main") {
            return Err("scoped verification cannot replace an implementation named main with the test runner".into());
        }
        let mut ast = self.ast.clone();
        select(&mut ast.items, "", keep, &self.graph);
        let entry = self.entry.display().to_string();
        // Files are named from the project root, as `fastc verify` names them.
        let root = self
            .entry
            .parent()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""));
        let render =
            |e: CompileError| specgate::render_error_in(&e.relocate(&self.files), &entry, root);
        specfile::bind(&mut ast, &self.specs, &self.source, None).map_err(render)?;
        let program = crate::driver::compile_order(ast, self.files.clone(), &self.source, &entry)
            .map_err(render)?;
        if run {
            let result = crate::testrun::run_program(
                self.entry,
                &Default::default(),
                Some(&self.ctx),
                VerifyLevel::V3,
                program,
            )
            .map_err(|e| e.to_string())?;
            if result.exit_code() != 0 {
                return Err(crate::testrun::render_text(&result, false));
            }
        }
        Ok(())
    }
}

/// What `fastc plan` prints after the orders, and `verify --only` after
/// a pass: an order's gate is the agent's loop, not a merge gate (it
/// compares nothing with the base, so a weakened spec re-approved with the
/// agent's own key passes it).
pub const MERGE_REMINDER: &str = "Each gate checks one order, for the agent's own loop; it is \
     not a merge gate. Before merging: `fastc spec check --since <base>`, `fastc diff \
     --deny-weakening` on each changed spec file, and `fastc verify --level V3` (a `fastc \
     merge-gate` command is planned for 2.0).";

/// Generate a static plan without executing any project code.
pub fn orders(root: &Path, since: Option<&str>) -> Result<Vec<Order>, String> {
    collect(root, since, None)
}

/// Verify one work order, using the usual verify report even for a
/// configuration error or an unknown ID.
pub fn verify(root: &Path, id: &str) -> crate::verify_all::Report {
    let (ok, summary, failure) = match collect(root, None, Some(id)) {
        Ok(orders) => match orders.into_iter().next() {
            Some(order) => (
                order.done(),
                format!("{} {} (V3)", order.id, order.status),
                order.failure,
            ),
            None => (false, format!("unknown spec function {id}"), None),
        },
        Err(e) => (false, format!("{id} failed"), Some(e)),
    };
    crate::verify_all::Report {
        ok,
        level: Some(VerifyLevel::V3),
        guarantees: None,
        steps: vec![crate::verify_all::Step {
            name: "spec",
            ok,
            // `verify --only` runs check, proof and tests for one item; it
            // doesn't tell them apart, so a failure is `Other` in telemetry.
            outcome: if ok {
                crate::verify_all::Outcome::Pass
            } else {
                crate::verify_all::Outcome::Other
            },
            summary,
            items: failure
                .into_iter()
                .map(|e| serde_json::json!({"message":e}))
                .collect(),
        }],
    }
}

fn collect(root: &Path, since: Option<&str>, only: Option<&str>) -> Result<Vec<Order>, String> {
    let entry = specgate::entry_file(root).unwrap_or_else(|| root.join("src/main.fc"));
    let ctx = crate::BuildContext::new(root).map_err(|e| e.to_string())?;
    let filename = entry.display().to_string();
    let source = if entry.exists() {
        std::fs::read_to_string(&entry).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let render = |e| specgate::render_error(&e);
    let mut ast = crate::parse(&source, &filename).map_err(render)?;
    let mut files =
        crate::driver::expand_modules(&mut ast, &filename, &source, ctx.dependency_dirs())
            .map_err(render)?;
    let specs = specfile::SpecSet::load(root, &mut files).map_err(render)?;
    files.add_prelude();
    let (lock, changed) = approvals(root, &specs, since)?;
    let mut bindings = BTreeMap::new();
    index(&ast.items, "", &mut bindings, &files, root, &entry);
    // Resolve imports on a separate copy. Keep successful qualifications even
    // when an unfinished sibling has unresolved names. The scoped compiler
    // resolves the original selected code again and enforces all errors.
    let mut qualified = ast.clone();
    let mut resolver = crate::resolve::Resolver::new(&source);
    let _ = resolver.resolve(&qualified);
    resolver.into_parts().1.apply(&mut qualified);
    let graph = TrustSurface::from_file(&qualified);
    let project = Project {
        ast,
        source,
        files,
        specs,
        entry: &entry,
        ctx,
        graph,
        bindings,
    };
    let mut orders = Vec::new();
    for (id, sf, f) in project.specs.specs() {
        if only.is_some_and(|n| n != id) {
            continue;
        }
        let approved = lock
            .get(&id)
            .ok_or_else(|| format!("missing approval for {id}"))?;
        let expanded = specfile::expand(sf, f)?;
        let mut order = Order {
            gate: format!("fastc verify --level V3 --only {id}"),
            id,
            spec_file: sf.path.clone(),
            approved_hash: approved.hash.clone(),
            source: approved.source.clone(),
            dependencies: BTreeSet::new(),
            files: BTreeSet::new(),
            implementations: vec![],
            estimated_clauses: expanded.requires.len()
                + expanded.ensures.len()
                + expanded.examples.len()
                + usize::from(expanded.panics_never),
            status: "unimplemented",
            failure: None,
        };
        for (name, b) in &project.bindings {
            if b.spec == order.id {
                order.files.insert(b.file.clone());
                order.implementations.push(name.clone());
                if b.stub {
                    order.status = "stub"
                }
            }
        }
        if order.implementations.is_empty() {
            order
                .files
                .insert(format!("src/{}.fc", sf.module.join("/")));
            order.files.insert(specfile::relative(root, &entry));
        }
        let keep = project.scope(&mut order);
        if since.is_some()
            && !changed.contains(&order.id)
            && changed.is_disjoint(&order.dependencies)
        {
            continue;
        }
        if !order.implementations.is_empty() && order.status != "stub" {
            order.failure = project.check(&keep, only.is_some()).err();
            order.status = if order.failure.is_some() {
                "failing"
            } else {
                "done"
            };
        }
        orders.push(order);
    }
    Ok(orders)
}

fn approvals(
    root: &Path,
    specs: &specfile::SpecSet,
    since: Option<&str>,
) -> Result<(specgate::Lock, BTreeSet<String>), String> {
    let lock = specgate::Lock::read(root)?.ok_or(
        "no approved specs.lock. Start with `fastc new --specs <name>` or see \
         https://docs.fastc-lang.com/language/spec-files/ for an existing project",
    )?;
    let mut cfg = crate::deps::Manifest::load(&root.join("fastc.toml"))
        .map_err(|e| e.to_string())?
        .specs;
    let mut changed = BTreeSet::new();
    if let Some(base) = since {
        if base.starts_with('-') {
            return Err("invalid git reference".into());
        }
        let approvers = specgate::approvers_at(root, base)?;
        if !approvers.is_empty() {
            cfg.approvers = approvers
        }
        for change in specgate::lock_changes_since(root, base, None, false)? {
            changed.insert(change.name);
        }
    }
    let gate = specgate::gate_report(root, Some(&lock), specs, false, &cfg)?;
    if let Some(item) = gate.unapproved().next() {
        return Err(format!("unapproved {}: {}", item.name, item.explanation()));
    }
    if !gate.tampered.is_empty() {
        return Err(format!("tampered specs.lock: {:?}", gate.tampered));
    }
    // A changed alias can change the meaning of every function in its
    // spec file without changing the function's own canonical source.
    let changed_files: BTreeSet<_> = lock
        .entries
        .iter()
        .filter(|e| e.kind == specgate::ItemKind::Type && changed.contains(&e.name))
        .map(|e| &e.file)
        .collect();
    changed.extend(
        lock.entries
            .iter()
            .filter(|e| changed_files.contains(&e.file))
            .map(|e| e.name.clone()),
    );
    Ok((lock, changed))
}
