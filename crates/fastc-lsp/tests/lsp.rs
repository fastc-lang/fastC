//! End-to-end tests: start `fastc-lsp`, talk JSON-RPC to it over stdio
//! (initialize, didOpen, didChange, hover, codeAction), read its
//! `publishDiagnostics` and `fastc/proved` notifications, and snapshot
//! what an editor would show.
//!
//! Tests that need the SMT tier skip when `z3` is not on PATH.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(120);

fn z3_available() -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|d| d.join("z3").is_file()))
        .unwrap_or(false)
}

/// A running server and the messages it has sent that no one has read.
struct Server {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    pending: Vec<Value>,
    next_id: i64,
    /// The `initialize` result.
    init: Value,
    /// The project directory; also `HOME` and the cache root.
    root: PathBuf,
    _dir: tempfile::TempDir,
}

fn read_message(r: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut buf = vec![0; len?];
    r.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

impl Server {
    /// A project (`fastc.toml` plus `files`, relative paths) and a server
    /// rooted at it. `manifest_extra` is appended to the manifest.
    fn start(files: &[(&str, &str)], manifest_extra: &str) -> Server {
        let dir = tempfile::Builder::new()
            .prefix("fastc_lsp_")
            .tempdir()
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("fastc.toml"),
            format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n{}",
                manifest_extra
            ),
        )
        .unwrap();
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_fastc-lsp"))
            .current_dir(&root)
            .env("HOME", &root)
            .env("XDG_CACHE_HOME", root.join(".cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start fastc-lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Some(msg) = read_message(&mut r) {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        });
        let mut s = Server {
            child,
            stdin,
            rx,
            pending: Vec::new(),
            next_id: 1,
            init: Value::Null,
            root,
            _dir: dir,
        };
        let root_uri = s.uri_of("");
        let init = s.request(
            "initialize",
            json!({
                "processId": null,
                "rootUri": root_uri.trim_end_matches('/'),
                "capabilities": {
                    "workspace": { "workspaceEdit": { "documentChanges": true } }
                },
                "initializationOptions": { "proveDebounceMs": 0 }
            }),
        );
        assert!(init["capabilities"].is_object(), "{}", init);
        s.init = init;
        s.notify("initialized", json!({}));
        s
    }

    fn uri_of(&self, rel: &str) -> String {
        let mut url = url_from_path(&self.root.join(rel));
        if rel.is_empty() && !url.ends_with('/') {
            url.push('/');
        }
        url
    }

    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let msg = self.wait_for(|m| m["id"] == json!(id) && m.get("method").is_none());
        assert!(msg.get("error").is_none(), "{} failed: {}", method, msg);
        msg["result"].clone()
    }

    /// The first unread message `pred` accepts, waiting for it if need be.
    fn wait_for(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.pending.iter().position(&pred) {
            return self.pending.remove(i);
        }
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(msg) if pred(&msg) => return msg,
                Ok(msg) => self.pending.push(msg),
                Err(RecvTimeoutError::Timeout) => {
                    panic!("timed out; unread messages: {:#?}", self.pending)
                }
                Err(RecvTimeoutError::Disconnected) => panic!("server exited"),
            }
        }
    }

    /// Open `rel` with `text` (or its contents on disk) at version 1.
    fn open(&mut self, rel: &str, text: Option<&str>) -> String {
        let uri = self.uri_of(rel);
        let text = match text {
            Some(t) => t.to_string(),
            None => std::fs::read_to_string(self.root.join(rel)).unwrap(),
        };
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "fastc", "version": 1, "text": text
            }}),
        );
        uri
    }

    fn change(&mut self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": text }]
            }),
        );
    }

    /// The diagnostics published for `uri` at `version`.
    fn diagnostics(&mut self, uri: &str, version: i32) -> Vec<Value> {
        let msg = self.wait_for(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"] == uri
                && m["params"]["version"] == version
        });
        msg["params"]["diagnostics"].as_array().unwrap().clone()
    }

    /// Wait for the background proof of `uri` at `version`, and return
    /// its summary and the diagnostics published with it.
    fn proved(&mut self, uri: &str, version: i32) -> (Value, Vec<Value>) {
        let summary = self.wait_for(|m| {
            m["method"] == "fastc/proved"
                && m["params"]["uri"] == uri
                && m["params"]["version"] == version
        });
        // The proof's diagnostics are published just before the summary:
        // the last publication for this version.
        let mut last = None;
        while let Some(i) = self.pending.iter().position(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"] == uri
                && m["params"]["version"] == version
        }) {
            last = Some(self.pending.remove(i));
        }
        let diags = last
            .map(|m| m["params"]["diagnostics"].as_array().unwrap().clone())
            .unwrap_or_default();
        (summary["params"].clone(), diags)
    }

    fn hover(&mut self, uri: &str, line: u32, character: u32) -> Value {
        self.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
    }

    fn code_actions(&mut self, uri: &str, range: Value, diagnostics: &[Value]) -> Vec<Value> {
        let r = self.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": range,
                "context": { "diagnostics": diagnostics }
            }),
        );
        r.as_array().cloned().unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn url_from_path(p: &Path) -> String {
    let s = p.display().to_string().replace('\\', "/");
    let s = if s.starts_with('/') {
        s
    } else {
        format!("/{}", s)
    };
    let mut out = String::from("file://");
    for c in s.chars() {
        match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '/' | '-' | '_' | '.' | '~' => out.push(c),
            ':' if out.len() <= 10 => out.push(c),
            c => {
                let mut b = [0; 4];
                for byte in c.encode_utf8(&mut b).bytes() {
                    out.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    out
}

/// `(line, character)` of the `nth` occurrence of `needle` in `text`,
/// shifted `offset` characters into it.
fn pos(text: &str, needle: &str, nth: usize, offset: u32) -> (u32, u32) {
    let at = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("`{}` #{} not in text", needle, nth))
        .0;
    let line = text[..at].matches('\n').count() as u32;
    let col = (at - text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0)) as u32;
    (line, col + offset)
}

/// Apply a `WorkspaceEdit`'s edits for `uri` to `text`, checking they
/// target `version`.
fn apply_edit(text: &str, edit: &Value, uri: &str, version: i32) -> String {
    let changes = edit["documentChanges"].as_array().expect("documentChanges");
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for doc in changes {
        assert_eq!(doc["textDocument"]["uri"], uri);
        assert_eq!(
            doc["textDocument"]["version"], version,
            "edit pinned to its version"
        );
        for e in doc["edits"].as_array().unwrap() {
            let off = |p: &Value| {
                let line = p["line"].as_u64().unwrap() as usize;
                let ch = p["character"].as_u64().unwrap() as usize;
                let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
                start + ch
            };
            edits.push((
                off(&e["range"]["start"]),
                off(&e["range"]["end"]),
                e["newText"].as_str().unwrap().to_string(),
            ));
        }
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    for (s, e, t) in edits {
        out.replace_range(s..e, &t);
    }
    out
}

/// A stable rendering of diagnostics for snapshots.
fn render_diags(diags: &[Value]) -> String {
    let sev = |v: &Value| match v.as_u64() {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "info",
        _ => "hint",
    };
    diags
        .iter()
        .map(|d| {
            format!(
                "{}:{}-{}:{} {} [{}] {}",
                d["range"]["start"]["line"],
                d["range"]["start"]["character"],
                d["range"]["end"]["line"],
                d["range"]["end"]["character"],
                sev(&d["severity"]),
                d["code"].as_str().unwrap_or(""),
                d["message"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn hover_text(h: &Value) -> String {
    h["contents"]["value"].as_str().unwrap_or("").to_string()
}

fn titles(actions: &[Value]) -> Vec<String> {
    actions
        .iter()
        .map(|a| a["title"].as_str().unwrap().to_string())
        .collect()
}

const TRANSFER: &str = "\
/// Moves `amount` out of `balance`.
@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn transfer(balance: i64, amount: i64) -> i64 {
    return (balance - amount);
}

// Only x = 0 satisfies the preconditions, so the counterexample is unique.
@requires(x >= 0)
@requires(x <= 0)
@ensures(result == 1)
fn pin(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    let b: i64 = cast(i64, 10);
    let left: i64 = transfer(b, b);
    let p: i32 = pin(0);
    return 0;
}
";

#[test]
fn initialize_advertises_hover_and_code_actions() {
    let s = Server::start(&[], "");
    let caps = &s.init["capabilities"];
    let shown = json!({
        "hoverProvider": caps["hoverProvider"],
        "codeActionProvider": caps["codeActionProvider"],
        "textDocumentSync": caps["textDocumentSync"],
    });
    insta::assert_snapshot!(
        "initialize_capabilities",
        serde_json::to_string_pretty(&shown).unwrap()
    );
}

#[test]
fn hover_shows_signature_capabilities_contracts_and_status() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = Server::start(&[("src/main.fc", TRANSFER)], "");
    let uri = s.open("src/main.fc", None);
    let (summary, _) = s.proved(&uri, 1);
    assert_eq!(summary["z3"], true);

    // On the definition.
    let (l, c) = pos(TRANSFER, "fn transfer", 0, 4);
    let def = hover_text(&s.hover(&uri, l, c));
    insta::assert_snapshot!("hover_definition", def);

    // On the call: the same hover.
    let (l, c) = pos(TRANSFER, "transfer(b", 0, 2);
    assert_eq!(hover_text(&s.hover(&uri, l, c)), def);

    let (l, c) = pos(TRANSFER, "fn pin", 0, 4);
    insta::assert_snapshot!("hover_pin", hover_text(&s.hover(&uri, l, c)));
}

#[test]
fn hover_on_prelude_function_refined_type_and_keyword() {
    let src = "\
/// A TCP port.
type Port = u16 where self > 0;

/// Whether `path` exists; needs read access to the file system.
@noalloc
fn present(fs_cap: ref(CapFsRead), path: raw(u8)) -> i32 {
    return fs::exists(fs_cap, path);
}

fn main() -> i32 {
    let p: Port = cast(u16, 80);
    let a: i32 = math::abs_i32(-3);
    return 0;
}
";
    let mut s = Server::start(&[("src/main.fc", src)], "");
    let uri = s.open("src/main.fc", None);
    assert_eq!(s.diagnostics(&uri, 1), Vec::<Value>::new());
    let (l, c) = pos(src, "fn present", 0, 4);
    insta::assert_snapshot!("hover_capabilities", hover_text(&s.hover(&uri, l, c)));
    let (l, c) = pos(src, "Port =", 0, 1);
    insta::assert_snapshot!("hover_refined_type", hover_text(&s.hover(&uri, l, c)));
    let (l, c) = pos(src, "abs_i32", 0, 2);
    insta::assert_snapshot!("hover_prelude_fn", hover_text(&s.hover(&uri, l, c)));
    let (l, c) = pos(src, "u16 where", 0, 1);
    assert!(hover_text(&s.hover(&uri, l, c)).contains("16-bit unsigned"));
}

#[test]
fn hover_works_across_modules() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let account = "\
/// Takes `amount` from `balance`.
@requires(balance >= 0)
@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
pub fn withdraw(balance: i64, amount: i64) -> i64 {
    return (balance - amount);
}
";
    let main = "\
mod account;

fn main() -> i32 {
    let left: i64 = account::withdraw(cast(i64, 100), cast(i64, 30));
    return 0;
}
";
    let mut s = Server::start(&[("src/account.fc", account), ("src/main.fc", main)], "");
    let uri = s.open("src/main.fc", None);
    let _ = s.proved(&uri, 1);
    let (l, c) = pos(main, "withdraw(", 0, 3);
    insta::assert_snapshot!("hover_across_modules", hover_text(&s.hover(&uri, l, c)));
}

#[test]
fn disproved_obligations_are_warnings_with_counterexamples() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = Server::start(&[("src/main.fc", TRANSFER)], "");
    let uri = s.open("src/main.fc", None);
    assert!(s.diagnostics(&uri, 1).is_empty(), "the check is clean");
    let (summary, diags) = s.proved(&uri, 1);
    assert_eq!(summary["disproved"], 2);
    // `transfer`'s counterexample is Z3's choice; `pin`'s is unique.
    let pin = diags
        .iter()
        .find(|d| d["message"].as_str().unwrap().contains("`pin`"))
        .unwrap();
    assert!(
        pin["message"]
            .as_str()
            .unwrap()
            .contains("counterexample result=0 x=0"),
        "{}",
        pin
    );
    insta::assert_snapshot!("diagnostics_v2", render_diags(&diags));
}

#[test]
fn v3_blockers_are_errors() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = "\
@requires(x >= 0)
@requires(x <= 0)
@ensures(result == 1)
fn pin(x: i32) -> i32 {
    return x;
}

// A loop without an @invariant: the postcondition stays a runtime check.
@requires(n >= 0)
@ensures(result == n)
fn count(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) {
        i = (i + 1);
    }
    return i;
}

fn main() -> i32 {
    return count(pin(0));
}
";
    let mut s = Server::start(
        &[("src/main.fc", src)],
        "\n[verification]\ndefault = \"V3\"\n",
    );
    let uri = s.open("src/main.fc", None);
    let (summary, diags) = s.proved(&uri, 1);
    assert_eq!(summary["level"], "V3");
    assert!(summary["blocking"].as_u64().unwrap() >= 1);
    insta::assert_snapshot!("diagnostics_v3", render_diags(&diags));
}

#[test]
fn suggested_requires_is_a_quick_fix_that_proves_the_obligation() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = Server::start(&[("src/main.fc", TRANSFER)], "");
    let uri = s.open("src/main.fc", None);
    let (_, diags) = s.proved(&uri, 1);
    let warning = diags
        .iter()
        .find(|d| d["message"].as_str().unwrap().contains("`transfer`"))
        .unwrap()
        .clone();
    let actions = s.code_actions(
        &uri,
        warning["range"].clone(),
        std::slice::from_ref(&warning),
    );
    insta::assert_snapshot!("repair_titles", titles(&actions).join("\n"));
    let fix = actions
        .iter()
        .find(|a| a["title"].as_str().unwrap().starts_with("Add @requires"))
        .unwrap();
    assert_eq!(fix["kind"], "quickfix");
    assert_eq!(fix["diagnostics"][0]["data"], warning["data"]);
    let repaired = apply_edit(TRANSFER, &fix["edit"], &uri, 1);
    assert!(
        repaired.contains("@ensures(result >= 0)\n@requires(amount <= balance)\nfn transfer"),
        "{}",
        repaired
    );
    assert!(repaired.contains("@ensures(result >= 0)"), "ensures kept");

    // The next check proves it.
    s.change(&uri, 2, &repaired);
    let (summary, diags) = s.proved(&uri, 2);
    assert_eq!(summary["disproved"], 1, "only `pin` is left");
    assert!(
        diags
            .iter()
            .all(|d| !d["message"].as_str().unwrap().contains("`transfer`")),
        "{:#?}",
        diags
    );
    let (l, c) = pos(&repaired, "fn transfer", 0, 4);
    let hover = hover_text(&s.hover(&uri, l, c));
    assert!(
        hover.contains("`@ensures(result >= 0)`") && hover.contains("proven (smt)"),
        "{}",
        hover
    );
    // No repair is offered once the obligation is proven.
    let (l, _) = pos(&repaired, "@ensures(result >= 0)", 0, 0);
    let range =
        json!({ "start": { "line": l, "character": 0 }, "end": { "line": l, "character": 5 } });
    let actions = s.code_actions(&uri, range, &[]);
    assert!(
        titles(&actions)
            .iter()
            .all(|t| !t.contains("amount <= balance")),
        "{:?}",
        titles(&actions)
    );
}

/// Open `broken`, take the Quick Fix for its first diagnostic, apply it,
/// and check the result compiles. Returns the action's title and the
/// fixed text.
fn fix_it_round_trip(broken: &str) -> (String, String) {
    let mut s = Server::start(&[], "");
    let uri = s.open("src/main.fc", Some(broken));
    let diags = s.diagnostics(&uri, 1);
    assert!(!diags.is_empty(), "expected an error in:\n{}", broken);
    let actions = s.code_actions(&uri, diags[0]["range"].clone(), &diags[..1]);
    let fix = actions
        .iter()
        .find(|a| a["kind"] == "quickfix")
        .unwrap_or_else(|| panic!("no quick fix: {:#?}", actions))
        .clone();
    let fixed = apply_edit(broken, &fix["edit"], &uri, 1);
    s.change(&uri, 2, &fixed);
    let after = s.diagnostics(&uri, 2);
    assert!(after.is_empty(), "{}\n{:#?}", fixed, after);
    (fix["title"].as_str().unwrap().to_string(), fixed)
}

#[test]
fn fix_it_missing_semicolon() {
    let (title, fixed) =
        fix_it_round_trip("fn main() -> i32 {\n    let x: i32 = 1\n    return x;\n}\n");
    insta::assert_snapshot!("fixit_semicolon", format!("{}\n---\n{}", title, fixed));
}

#[test]
fn fix_it_parenthesise_chained_operators() {
    let (title, fixed) = fix_it_round_trip(
        "fn f(a: i32, b: i32, c: i32) -> i32 {\n    return a * b + c;\n}\n\nfn main() -> i32 {\n    return f(1, 2, 3);\n}\n",
    );
    insta::assert_snapshot!("fixit_parens", format!("{}\n---\n{}", title, fixed));
}

#[test]
fn fix_it_moves_contract_out_of_body() {
    let (title, fixed) = fix_it_round_trip(
        "fn f(x: i32) -> i32 {\n    @requires(x > 0)\n    @ensures(result > 0)\n    return x;\n}\n\nfn main() -> i32 {\n    return f(1);\n}\n",
    );
    assert!(
        fixed.contains("@ensures(result > 0)"),
        "the @ensures moves, intact"
    );
    insta::assert_snapshot!(
        "fixit_contract_in_body",
        format!("{}\n---\n{}", title, fixed)
    );
}

#[test]
fn stale_and_non_source_documents_get_nothing() {
    let mut s = Server::start(&[], "");
    // A specification file is not a fastC source: no diagnostics, no
    // actions, no hover.
    let spec = s.open("specs/bank.fcs", Some("fn f(x: i32) -> i32\n"));
    let range =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } });
    let r = s.request(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": spec }, "range": range, "context": { "diagnostics": [] } }),
    );
    assert!(r.is_null(), "{}", r);
    assert!(s.hover(&spec, 0, 3).is_null());

    // Edits carry the version they were computed for.
    let broken = "fn main() -> i32 {\n    let x: i32 = 1\n    return x;\n}\n";
    let uri = s.open("src/main.fc", Some(broken));
    let diags = s.diagnostics(&uri, 1);
    s.change(&uri, 7, broken);
    let _ = s.diagnostics(&uri, 7);
    let actions = s.code_actions(&uri, diags[0]["range"].clone(), &diags);
    assert_eq!(
        actions[0]["edit"]["documentChanges"][0]["textDocument"]["version"],
        7
    );
    let published = s
        .pending
        .iter()
        .filter(|m| m["params"]["uri"] == spec)
        .count();
    assert_eq!(published, 0, "nothing published for the spec file");
}
