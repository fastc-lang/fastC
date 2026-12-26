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
                without_solver_model(d["message"].as_str().unwrap_or(""))
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The solver model a runtime check's reason carries differs between Z3
/// releases, so snapshots show `(solver model: ..)` in its place.
fn without_solver_model(message: &str) -> String {
    const KEY: &str = "(solver model: ";
    let Some(start) = message.find(KEY) else {
        return message.to_string();
    };
    let body = start + KEY.len();
    let end = message[body..]
        .find(')')
        .map_or(message.len(), |i| body + i);
    format!("{}{}..{}", &message[..start], KEY, &message[end..])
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
fn initialize_advertises_capabilities() {
    let s = Server::start(&[], "");
    let caps = &s.init["capabilities"];
    assert!(caps.get("renameProvider").is_none(), "{caps}");
    let shown = json!({
        "hoverProvider": caps["hoverProvider"],
        "codeActionProvider": caps["codeActionProvider"],
        "textDocumentSync": caps["textDocumentSync"],
        "definitionProvider": caps["definitionProvider"],
        "documentFormattingProvider": caps["documentFormattingProvider"],
        "referencesProvider": caps["referencesProvider"],
        "implementationProvider": caps["implementationProvider"],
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
fn hover_lists_what_a_function_assumes() {
    // #183: an extern function reached through a helper, and the helper's
    // unsafe block. Decided without Z3 (no contracts).
    let src = "\
extern \"C\" {
    fn getpid() -> i32;
}

fn pid() -> i32 {
    unsafe {
        return getpid();
    }
}

fn wrapped() -> i32 {
    return pid();
}

fn main() -> i32 {
    return wrapped();
}
";
    let mut s = Server::start(&[("src/main.fc", src)], "");
    let uri = s.open("src/main.fc", None);
    s.proved(&uri, 1);
    let (l, c) = pos(src, "fn wrapped", 0, 4);
    let text = hover_text(&s.hover(&uri, l, c));
    assert!(
        text.contains("**assumes:** `extern_call` getpid (indirect); `reaches_unsafe` pid"),
        "{}",
        text
    );
    let (l, c) = pos(src, "fn pid", 0, 4);
    let text = hover_text(&s.hover(&uri, l, c));
    assert!(
        text.contains("**assumes:** `extern_call` getpid; `unsafe_block` block 1"),
        "{}",
        text
    );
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

fn pass(x: untrusted(i32)) -> untrusted(i32) { return x; }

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
    let (l, c) = pos(src, "untrusted", 0, 1);
    assert!(hover_text(&s.hover(&uri, l, c)).contains("**untrusted(T)**"));
}

/// RFC 0031: a word reserved for 2.1 is a diagnostic, and its hover says
/// what it is reserved for.
#[test]
fn reserved_word_is_diagnosed_and_hovered() {
    let src = "fn main() -> i32 {\n    let view: i32 = 1;\n    return view;\n}\n";
    let mut s = Server::start(&[("src/main.fc", src)], "");
    let uri = s.open("src/main.fc", None);
    let diags = s.diagnostics(&uri, 1);
    assert!(
        diags.iter().any(|d| d["message"]
            .as_str()
            .is_some_and(|m| m.contains("`view` is reserved for 2.1 (views and iteration)"))),
        "{diags:?}"
    );
    let (l, c) = pos(src, "view", 0, 1);
    assert!(hover_text(&s.hover(&uri, l, c)).contains("Reserved word (2.1: views and iteration"));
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
    // A file that is neither a source nor a spec file: no diagnostics,
    // no actions, no hover.
    let notes = s.open("notes.txt", Some("fn f(x: i32) -> i32\n"));
    let range =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } });
    let r = s.request(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": notes }, "range": range, "context": { "diagnostics": [] } }),
    );
    assert!(r.is_null(), "{}", r);
    assert!(s.hover(&notes, 0, 3).is_null());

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
        .filter(|m| m["params"]["uri"] == notes)
        .count();
    assert_eq!(published, 0, "nothing published for the text file");
}

// ---- Spec files and @implements (#164) ----

const SPEC: &str = "\
/// `x` limited to `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

type Small = i32 where (self > -1000) && (self < 1000);

@ensures(result >= x)
spec fn inc(x: Small) -> i32;

@ensures(result < x)
spec fn dec(x: Small) -> i32;

spec fn unused(x: i32) -> i32;
";

/// What `specs.lock` approved: `inc` promised more (so it is now
/// weakened), `dec` less (changed, not weaker), `old` is gone and
/// `unused` is new.
const APPROVED: &str = "\
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

type Small = i32 where (self > -1000) && (self < 1000);

@ensures(result > x)
spec fn inc(x: Small) -> i32;

@ensures(result <= x)
spec fn dec(x: Small) -> i32;

spec fn old(x: i32) -> i32;
";

const IMPLS: &str = "\
@implements(math::clamp)
fn clamp_fast(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

@implements(math::clamp)
@ensures(result >= 0)
fn clamp_wrong(x: i32, lo: i32, hi: i32) -> i32 {
    return x;
}

@implements(math::inc)
fn inc(x: i32) -> i32 {
    return (x + 1);
}

@implements(math::dec)
fn dec(x: i32) -> i32 {
    return (x - 1);
}

fn main() -> i32 {
    let a: i32 = clamp_fast(5, 0, 10);
    let b: i32 = clamp_wrong(5, 0, 10);
    let c: i32 = inc(1);
    let d: i32 = dec(1);
    return 0;
}
";

/// `specs.lock` approving `APPROVED`, as `fastc spec approve` writes it.
fn approved_lock() -> String {
    let sf = fastc::specfile::check_source(APPROVED, "specs/math.fcs").unwrap();
    let set = fastc::specfile::SpecSet { files: vec![sf] };
    fastc::specgate::Lock::from_specs(&set).render()
}

fn spec_project() -> Server {
    let lock = approved_lock();
    Server::start(
        &[
            ("specs/math.fcs", SPEC),
            ("src/main.fc", IMPLS),
            ("specs.lock", lock.as_str()),
        ],
        "",
    )
}

/// `path:line:col` for each location, relative to the project.
fn render_locations(s: &Server, v: &Value) -> String {
    let list = match v {
        Value::Array(a) => a.clone(),
        Value::Null => Vec::new(),
        one => vec![one.clone()],
    };
    let root = s.uri_of("");
    list.iter()
        .map(|l| {
            format!(
                "{}:{}:{}-{}:{}",
                l["uri"].as_str().unwrap().trim_start_matches(root.as_str()),
                l["range"]["start"]["line"],
                l["range"]["start"]["character"],
                l["range"]["end"]["line"],
                l["range"]["end"]["character"]
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn position_request(
    s: &mut Server,
    method: &str,
    uri: &str,
    at: (u32, u32),
    extra: Value,
) -> Value {
    let mut params = json!({
        "textDocument": { "uri": uri },
        "position": { "line": at.0, "character": at.1 }
    });
    if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    s.request(method, params)
}

#[test]
fn spec_file_errors_are_diagnostics() {
    let mut s = Server::start(&[], "");
    let uri = s.open(
        "specs/bank.fcs",
        Some("use std::io;\n\nspec fn f(x: i32) -> i32;\n"),
    );
    let imports = s.diagnostics(&uri, 1);
    s.change(
        &uri,
        2,
        "type Amount = Money;\n\nspec fn f(x: Account) -> i32;\n\nspec fn f(x: i32) -> i32;\n",
    );
    let types = s.diagnostics(&uri, 2);
    insta::assert_snapshot!(
        "spec_errors",
        format!("{}\n---\n{}", render_diags(&imports), render_diags(&types))
    );
    // Fixed: the only thing left is the unimplemented spec.
    s.change(&uri, 3, "spec fn f(x: i32) -> i32;\n");
    let fixed = s.diagnostics(&uri, 3);
    assert!(
        fixed
            .iter()
            .all(|d| d["code"] != "fastc::parse" && d["code"] != "fastc::resolve"),
        "{:#?}",
        fixed
    );
}

#[test]
fn spec_file_shows_unimplemented_specs_and_approval_state() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH (weakened vs changed needs it)");
        return;
    }
    let mut s = spec_project();
    let uri = s.open("specs/math.fcs", None);
    let diags = s.diagnostics(&uri, 1);
    insta::assert_snapshot!("spec_gate", render_diags(&diags));

    // Implementing `unused` in an open source clears its warning (the
    // spec file is re-published at the same version).
    let main = s.uri_of("src/main.fc");
    let with_unused = format!(
        "{}\n@implements(math::unused)\nfn unused_impl(x: i32) -> i32 {{\n    return x;\n}}\n",
        IMPLS
    );
    s.open("src/main.fc", Some(&with_unused));
    let again = s.diagnostics(&uri, 1);
    assert!(
        again
            .iter()
            .all(|d| d["code"] != "fastc::spec::unimplemented"),
        "{:#?}",
        again
    );
    let _ = main;

    // Read-only: the lock is untouched, and there is no code action on
    // the spec file, so nothing can approve or weaken a spec from here.
    let range =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 14, "character": 0 } });
    let r = s.request(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": uri }, "range": range, "context": { "diagnostics": diags } }),
    );
    assert!(r.is_null(), "{}", r);
    assert_eq!(
        std::fs::read_to_string(s.root.join("specs.lock")).unwrap(),
        approved_lock()
    );
}

#[test]
fn spec_file_formatting() {
    let messy = "/// Clamp.\n@requires(lo<=hi)\n@ensures((result>=lo)&&(result<=hi))\nspec   fn clamp(x:i32,lo:i32,hi:i32)->i32;\ntype Small=i32 where self>0;\n";
    let mut s = Server::start(&[("specs/math.fcs", messy)], "");
    let uri = s.open("specs/math.fcs", None);
    let edits = s.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    let edits = edits.as_array().unwrap();
    assert_eq!(edits.len(), 1);
    let formatted = edits[0]["newText"].as_str().unwrap().to_string();
    assert_eq!(
        formatted,
        fastc::fmt::format_spec(messy, "specs/math.fcs").unwrap()
    );
    insta::assert_snapshot!("spec_formatted", formatted);

    // Formatted text: no edits.
    s.change(&uri, 2, &formatted);
    let edits = s.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert_eq!(edits, json!([]));
}

#[test]
fn navigate_between_specs_and_implementations() {
    let mut s = spec_project();
    let main = s.open("src/main.fc", None);
    let spec = s.open("specs/math.fcs", None);

    // From `@implements(math::clamp)` to the spec.
    let at = pos(IMPLS, "math::clamp", 1, 7);
    let def = position_request(&mut s, "textDocument/definition", &main, at, json!({}));
    // From the spec to its implementations.
    let at = pos(SPEC, "fn clamp", 0, 4);
    let impls = position_request(&mut s, "textDocument/implementation", &spec, at, json!({}));
    let refs = position_request(
        &mut s,
        "textDocument/references",
        &spec,
        at,
        json!({ "context": { "includeDeclaration": true } }),
    );
    let def_from_spec = position_request(&mut s, "textDocument/definition", &spec, at, json!({}));
    assert_eq!(def_from_spec, impls);
    // From `@implements(...)`, references list the spec and every
    // implementation.
    let at = pos(IMPLS, "math::clamp", 0, 2);
    let refs_from_impl = position_request(
        &mut s,
        "textDocument/references",
        &main,
        at,
        json!({ "context": { "includeDeclaration": true } }),
    );
    assert_eq!(refs_from_impl, refs);
    // A refined type in the spec file goes to its declaration.
    let at = pos(SPEC, "x: Small", 0, 4);
    let alias = position_request(&mut s, "textDocument/definition", &spec, at, json!({}));
    insta::assert_snapshot!(
        "spec_navigation",
        format!(
            "definition from @implements:\n{}\nimplementations:\n{}\nreferences:\n{}\nalias:\n{}",
            render_locations(&s, &def),
            render_locations(&s, &impls),
            render_locations(&s, &refs),
            render_locations(&s, &alias)
        )
    );
}

/// `text` with each counterexample replaced by `<cx>`: where a clause
/// has several, which one Z3 returns depends on its version.
fn redact_counterexamples(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("counterexample ") {
        let (head, tail) = rest.split_at(i + "counterexample ".len());
        out.push_str(head);
        let end = if let Some(quoted) = tail.strip_prefix('`') {
            quoted.find('`').map(|j| j + 2)
        } else {
            tail.find(')')
        };
        let end = end.unwrap_or(tail.len());
        out.push_str("<cx>");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[test]
fn hover_shows_spec_clauses_and_implementation_status() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = spec_project();
    let main = s.open("src/main.fc", None);
    assert_eq!(s.diagnostics(&main, 1), Vec::<Value>::new());
    let (_, diags) = s.proved(&main, 1);
    // `clamp_wrong` fails its spec's `@ensures`: reported on its
    // `@implements(...)`, since the clause is in the spec file.
    insta::assert_snapshot!(
        "spec_obligation_diagnostics",
        redact_counterexamples(&render_diags(&diags))
    );

    let (l, c) = pos(IMPLS, "fn clamp_wrong", 0, 4);
    insta::assert_snapshot!(
        "hover_implementation",
        redact_counterexamples(&hover_text(&s.hover(&main, l, c)))
    );
    // At a call: the same hover.
    let (l2, c2) = pos(IMPLS, "clamp_wrong(5", 0, 2);
    assert_eq!(
        hover_text(&s.hover(&main, l2, c2)),
        hover_text(&s.hover(&main, l, c))
    );

    // No code action adds a @requires to an implementation (binding would
    // reject it) or edits anything but this file.
    let range =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 40, "character": 0 } });
    let actions = s.code_actions(&main, range, &diags);
    for a in &actions {
        assert!(
            !a["title"].as_str().unwrap().contains("@requires"),
            "{}",
            a["title"]
        );
        for doc in a["edit"]["documentChanges"].as_array().unwrap() {
            assert_eq!(doc["textDocument"]["uri"], main);
        }
    }

    let spec = s.open("specs/math.fcs", None);
    let _ = s.diagnostics(&spec, 1);
    let (l, c) = pos(SPEC, "fn clamp", 0, 4);
    insta::assert_snapshot!("hover_spec", hover_text(&s.hover(&spec, l, c)));
    let (l, c) = pos(SPEC, "fn unused", 0, 4);
    insta::assert_snapshot!(
        "hover_spec_unimplemented",
        hover_text(&s.hover(&spec, l, c))
    );
}

const PANICS_EXAMPLES: &str = "\
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@example(clamp(5, 0, 3) == 3)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

fn main() -> i32 {
    return add(1, 2) + clamp(1, 0, 3);
}
";

#[test]
fn panics_never_and_examples_show_in_hover_and_diagnostics() {
    // #179, #180.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = Server::start(&[("src/main.fc", PANICS_EXAMPLES)], "");
    let uri = s.open("src/main.fc", None);
    let (_, diags) = s.proved(&uri, 1);
    let codes: Vec<&str> = diags.iter().filter_map(|d| d["code"].as_str()).collect();
    assert!(codes.contains(&"fastc::panics"), "{diags:?}");
    assert!(codes.contains(&"fastc::example"), "{diags:?}");
    let panics = diags.iter().find(|d| d["code"] == "fastc::panics").unwrap();
    assert!(
        panics["message"]
            .as_str()
            .unwrap()
            .contains("overflow `a + b`"),
        "{panics}"
    );

    let (l, c) = pos(PANICS_EXAMPLES, "fn add", 0, 4);
    let h = hover_text(&s.hover(&uri, l, c));
    assert!(h.contains("**panics:** never, **not proven**"), "{h}");
    let (l, c) = pos(PANICS_EXAMPLES, "fn clamp", 0, 4);
    let h = hover_text(&s.hover(&uri, l, c));
    assert!(h.contains("**examples:**"), "{h}");
    assert!(h.contains("underdetermined"), "{h}");
}

const ACCOUNT: &str = "\
@requires(balance >= 0)
@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
pub fn withdraw(balance: i64, amount: i64) -> i64 {
    return (balance - amount);
}
";

const SHOP: &str = "\
@requires(price >= 0)
@requires(price <= 100)
pub fn buy(price: i64) -> i64 {
    return account::withdraw(cast(i64, 100), price);
}

pub fn refund(price: i64) -> i64 {
    return account::withdraw(cast(i64, 10), price);
}
";

const SHOP_MAIN: &str = "\
mod account;
mod shop;

fn main() -> i32 {
    let left: i64 = shop::buy(cast(i64, 30));
    return 0;
}
";

#[test]
fn module_file_is_checked_in_its_project() {
    // #253: a module file used to be checked on its own, so every
    // reference to another module was an unresolved name.
    let mut s = Server::start(
        &[
            ("src/account.fc", ACCOUNT),
            ("src/shop.fc", SHOP),
            ("src/main.fc", SHOP_MAIN),
        ],
        "",
    );
    let uri = s.open("src/shop.fc", None);
    assert_eq!(
        render_diags(&s.diagnostics(&uri, 1)),
        "",
        "the project checks"
    );

    // An error in the module file points into it.
    let broken = SHOP.replace(
        "return account::withdraw(cast(i64, 10), price);",
        "return true;",
    );
    s.change(&uri, 2, &broken);
    let diags = s.diagnostics(&uri, 2);
    assert_eq!(diags.len(), 1, "{diags:?}");
    let (l, _) = pos(&broken, "return true;", 0, 0);
    assert_eq!(diags[0]["range"]["start"]["line"], l, "{diags:?}");

    // Another module's unsaved text is what the project is checked with:
    // removing `withdraw` from the open (unsaved) `account.fc` breaks
    // `shop.fc`, reported in `shop.fc`.
    s.change(&uri, 3, SHOP);
    assert!(s.diagnostics(&uri, 3).is_empty());
    let account = s.open(
        "src/account.fc",
        Some("pub fn other() -> i32 {\n    return 1;\n}\n"),
    );
    let _ = s.diagnostics(&account, 1);
    s.change(&uri, 4, &format!("{SHOP}\n"));
    let diags = s.diagnostics(&uri, 4);
    assert!(
        render_diags(&diags).contains("withdraw"),
        "{}",
        render_diags(&diags)
    );
}

#[test]
fn module_file_is_proven_in_its_project() {
    // #253: a module file's obligations are proven with the project, and
    // reported at their place in the file.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut s = Server::start(
        &[
            ("src/account.fc", ACCOUNT),
            ("src/shop.fc", SHOP),
            ("src/main.fc", SHOP_MAIN),
        ],
        "",
    );
    let uri = s.open("src/shop.fc", None);
    assert!(s.diagnostics(&uri, 1).is_empty());
    let (summary, diags) = s.proved(&uri, 1);
    assert!(summary["disproved"].as_u64().unwrap() >= 1, "{summary}");
    // `refund` may withdraw more than 10: the call-site precondition is
    // disproved, on the call in `shop.fc`.
    let (l, _) = pos(SHOP, "account::withdraw(cast(i64, 10)", 0, 0);
    assert!(
        diags
            .iter()
            .any(|d| d["range"]["start"]["line"] == l && d["severity"] == 2),
        "{}",
        render_diags(&diags)
    );
}
