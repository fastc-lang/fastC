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
    shared_files: BTreeMap<String, Vec<String>>,
    implementations: Vec<String>,
    estimated_clauses: usize,
    gate: String,
    /// Since 2.0 (#232): the lock resource an agent acquires to claim the
    /// order, `order:<id>` (`grite lock acquire order:<id>`).
    claim: String,
    status: &'static str,
    #[serde(skip)]
    failure: Option<String>,
}

/// The lock resource for claiming the order `id`.
pub fn claim_resource(id: &str) -> String {
    format!("order:{id}")
}

/// The label that ties a grite issue to one approved version of a spec:
/// `spec:` and the first 12 hex digits of its approved SHA-256.
pub fn spec_label(approved_hash: &str) -> String {
    let hex = approved_hash.trim_start_matches("sha256:");
    format!("spec:{}", &hex[..hex.len().min(12)])
}

/// Quote `s` for a POSIX shell.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

impl Order {
    /// Render a human summary or a quoted issue creation command.
    pub fn line(&self, grite: bool) -> String {
        if grite {
            let mut cmd = String::from("grite issue create");
            for label in self.labels() {
                cmd.push_str(" --label ");
                cmd.push_str(&sh_quote(&label));
            }
            format!(
                "{cmd} --title {} --body {}",
                sh_quote(&self.title()),
                sh_quote(&self.body())
            )
        } else {
            format!("{}  {}", self.id, self.details())
        }
    }

    /// The grite issue title.
    pub fn title(&self) -> String {
        format!("Implement {}", self.id)
    }

    /// The grite labels: `fastc`, `fastc-order`, `order:<id>` and
    /// `spec:<hash>` (the approved version the issue is for).
    pub fn labels(&self) -> Vec<String> {
        vec![
            "fastc".into(),
            ORDER_LABEL.into(),
            claim_resource(&self.id),
            spec_label(&self.approved_hash),
        ]
    }

    /// The grite issue body: what to implement and how it is accepted.
    pub fn body(&self) -> String {
        format!(
            "{}\n\nClaim: grite lock acquire {} --ttl 3600 (from the main checkout)\n\
             Gate: {}\nMerge: fastc merge-gate --base <base> --order {}\n\
             Never edit specs/, specs.lock or fastc.toml; ask for a spec change instead.",
            self.details(),
            self.claim,
            self.gate,
            self.id
        )
    }

    /// Advisory only: claiming an order does not lock its files.
    pub fn overlap_warning(&self) -> Option<String> {
        if self.shared_files.is_empty() {
            return None;
        }
        let overlaps = self
            .shared_files
            .iter()
            .map(|(file, peers)| format!("{file} with {}", peers.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        Some(format!(
            "Shared files: {overlaps}. Claim these orders together in one fork, \
             run them in sequence, or split the module into one file per order."
        ))
    }

    fn details(&self) -> String {
        let mut details = format!(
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
        if let Some(warning) = self.overlap_warning() {
            details.push_str(" | ");
            details.push_str(&warning);
        }
        details
    }

    /// Whether the requested checks passed.
    pub fn done(&self) -> bool {
        self.status == "done"
    }

    /// The qualified spec function.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// `unimplemented`, `stub`, `failing` or `done`.
    pub fn status(&self) -> &'static str {
        self.status
    }

    /// Why a `failing` order fails.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The approved SHA-256 of the spec.
    pub fn approved_hash(&self) -> &str {
        &self.approved_hash
    }

    /// The order's implementation files.
    pub fn files(&self) -> &BTreeSet<String> {
        &self.files
    }

    /// Whether the order has a finished (not `@stub`) implementation.
    pub fn implemented(&self) -> bool {
        !self.implementations.is_empty() && self.status != "stub"
    }
}

/// The label every work-order issue carries.
pub const ORDER_LABEL: &str = "fastc-order";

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
    Ok(annotate_overlaps(collect(root, since, None, false)?.0))
}

// Index only the unfinished orders in this plan, including suggested paths
// for missing bodies. Keep scheduling advice separate from verification.
fn annotate_overlaps(mut orders: Vec<Order>) -> Vec<Order> {
    let mut owners = BTreeMap::<String, Vec<String>>::new();
    for order in orders.iter().filter(|o| !o.done()) {
        for file in &order.files {
            owners
                .entry(file.clone())
                .or_default()
                .push(order.id.clone());
        }
    }
    for order in orders.iter_mut().filter(|o| !o.done()) {
        for file in &order.files {
            let ids = &owners[file];
            if ids.len() > 1 {
                order.shared_files.insert(
                    file.clone(),
                    ids.iter().filter(|id| **id != order.id).cloned().collect(),
                );
            }
        }
    }
    orders
}

/// Every order, with each finished implementation verified as its
/// order's gate would (`fastc verify --level V3 --only ID`, tests
/// included). For grite sync (#232); executes project tests.
pub fn verified_orders(root: &Path) -> Result<Vec<Order>, String> {
    Ok(annotate_overlaps(collect(root, None, None, true)?.0))
}

/// [`verified_orders`], and every function that is a `@stub` or calls
/// one, directly or not: tests of those can't pass until the stubs are
/// finished.
pub fn verified_plan(root: &Path) -> Result<(Vec<Order>, BTreeSet<String>), String> {
    collect(root, None, None, true)
}

fn stubs(items: &[Item], prefix: &str, out: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Fn(f) if f.is_stub() => {
                out.insert(format!("{prefix}{}", f.name));
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    stubs(body, &format!("{prefix}{}::", m.name), out)
                }
            }
            _ => {}
        }
    }
}

/// The functions of `graph` that reach one of `stubs` (themselves included).
fn reaching(graph: &TrustSurface, stubs: &BTreeSet<String>) -> BTreeSet<String> {
    let mut callers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, f) in &graph.functions {
        for c in &f.calls {
            callers.entry(c.as_str()).or_default().push(name.as_str());
        }
    }
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<&str> = stubs.iter().map(String::as_str).collect();
    while let Some(name) = todo.pop() {
        if out.insert(name.to_string()) {
            todo.extend(callers.get(name).into_iter().flatten().copied());
        }
    }
    out
}

/// Verify one work order, using the usual verify report even for a
/// configuration error or an unknown ID.
pub fn verify(root: &Path, id: &str) -> crate::verify_all::Report {
    let (ok, summary, failure) = match collect(root, None, Some(id), true) {
        Ok((orders, _)) => match orders.into_iter().next() {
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

fn collect(
    root: &Path,
    since: Option<&str>,
    only: Option<&str>,
    run: bool,
) -> Result<(Vec<Order>, BTreeSet<String>), String> {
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
    let mut stubbed = BTreeSet::new();
    stubs(&ast.items, "", &mut stubbed);
    let blocked = reaching(&graph, &stubbed);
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
            claim: claim_resource(&id),
            id,
            spec_file: sf.path.clone(),
            approved_hash: approved.hash.clone(),
            source: approved.source.clone(),
            dependencies: BTreeSet::new(),
            files: BTreeSet::new(),
            shared_files: BTreeMap::new(),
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
            order.failure = project.check(&keep, run).err();
            order.status = if order.failure.is_some() {
                "failing"
            } else {
                "done"
            };
        }
        orders.push(order);
    }
    Ok((orders, blocked))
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

/// `fastc plan --grite --apply` (#232): keep one open grite issue per
/// unfinished order and close the issues of finished ones. fastC runs
/// grite only for this explicit request, in the project directory, which
/// must be the main checkout: grite keeps its state in the repository's
/// git refs, so in an agentvfs fork (a copy of `.git`) it would write to
/// the copy.
pub mod grite {
    use super::{ORDER_LABEL, Order, spec_label};
    use serde::Serialize;
    use std::collections::BTreeMap;
    use std::path::Path;

    /// What the sync did to one issue.
    #[derive(Serialize, Debug, Clone, PartialEq, Eq)]
    pub struct Action {
        /// `created`, `kept`, `closed` or `superseded`.
        pub action: &'static str,
        pub order: String,
        pub issue_id: String,
    }

    /// The grite executable: `FASTC_GRITE`, else `grite` on `PATH`.
    fn exe() -> String {
        std::env::var("FASTC_GRITE").unwrap_or_else(|_| "grite".into())
    }

    /// Run `grite <args> --json` in `root` and return `data`. Retries a
    /// busy database (grite's sled store takes a non-blocking lock).
    fn call(root: &Path, args: &[&str]) -> Result<serde_json::Value, String> {
        let mut last = String::new();
        for attempt in 0..6u64 {
            let out = std::process::Command::new(exe())
                .args(args)
                .arg("--json")
                .current_dir(root)
                .output()
                .map_err(|e| {
                    format!(
                        "could not run grite ({e}); install it or set FASTC_GRITE \
                         (https://github.com/tokenshore/grite)"
                    )
                })?;
            let text = String::from_utf8_lossy(&out.stdout);
            let v: serde_json::Value = serde_json::from_str(text.trim()).map_err(|_| {
                format!(
                    "grite {} gave no JSON: {}{}",
                    args.join(" "),
                    text.trim(),
                    String::from_utf8_lossy(&out.stderr).trim()
                )
            })?;
            if v["ok"] == serde_json::Value::Bool(true) {
                return Ok(v["data"].clone());
            }
            let code = v["error"]["code"].as_str().unwrap_or("");
            last = format!(
                "grite {} failed: {}",
                args.join(" "),
                v["error"]["message"].as_str().unwrap_or(code)
            );
            if code != "db_busy" {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200 * (attempt + 1)));
        }
        Err(last)
    }

    /// Bring the grite issues in `root` in line with `orders`.
    pub fn sync(root: &Path, orders: &[Order]) -> Result<Vec<Action>, String> {
        let data = call(
            root,
            &["issue", "list", "--label", ORDER_LABEL, "--state", "open"],
        )?;
        // order ID -> [(issue ID, labels)]
        let mut open: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
        for issue in data["issues"].as_array().into_iter().flatten() {
            let labels: Vec<String> = issue["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect();
            let Some(id) = issue["issue_id"].as_str() else {
                continue;
            };
            if let Some(order) = labels.iter().find_map(|l| l.strip_prefix("order:")) {
                open.entry(order.to_string())
                    .or_default()
                    .push((id.to_string(), labels.clone()));
            }
        }
        let mut actions = Vec::new();
        for order in orders {
            let label = spec_label(order.approved_hash());
            let issues = open.remove(order.id()).unwrap_or_default();
            let mut current = false;
            for (issue, labels) in issues {
                let (action, why) = if order.done() {
                    (
                        "closed",
                        format!(
                            "fastC: `{}` passes `{}` (fastc plan --grite --apply)",
                            order.id(),
                            order.gate
                        ),
                    )
                } else if labels.contains(&label) && !current {
                    current = true;
                    actions.push(Action {
                        action: "kept",
                        order: order.id().into(),
                        issue_id: issue,
                    });
                    continue;
                } else {
                    (
                        "superseded",
                        format!(
                            "fastC: the approved spec of `{}` is now {}; see the issue \
                             labelled {} (fastc plan --grite --apply)",
                            order.id(),
                            order.approved_hash(),
                            label
                        ),
                    )
                };
                call(root, &["issue", "comment", &issue, "--body", &why])?;
                call(root, &["issue", "close", &issue])?;
                actions.push(Action {
                    action,
                    order: order.id().into(),
                    issue_id: issue,
                });
            }
            if !order.done() && !current {
                let mut args = vec!["issue".to_string(), "create".into()];
                for l in order.labels() {
                    args.push("--label".into());
                    args.push(l);
                }
                args.extend([
                    "--title".into(),
                    order.title(),
                    "--body".into(),
                    order.body(),
                ]);
                let argv: Vec<&str> = args.iter().map(String::as_str).collect();
                let data = call(root, &argv)?;
                actions.push(Action {
                    action: "created",
                    order: order.id().into(),
                    issue_id: data["issue_id"].as_str().unwrap_or("").to_string(),
                });
            }
        }
        // Issues for spec functions that are no longer approved.
        for (order, issues) in open {
            for (issue, _) in issues {
                let why = format!(
                    "fastC: `{order}` is no longer an approved spec function \
                     (fastc plan --grite --apply)"
                );
                call(root, &["issue", "comment", &issue, "--body", &why])?;
                call(root, &["issue", "close", &issue])?;
                actions.push(Action {
                    action: "superseded",
                    order: order.clone(),
                    issue_id: issue,
                });
            }
        }
        Ok(actions)
    }
}
