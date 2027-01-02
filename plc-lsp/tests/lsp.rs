//! End to end: the built `plc-lsp` binary over stdio against a temp vault.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tower_lsp::lsp_types::Url;

const A: &str = "# A
see [[Дар]] and [[b#Second|bb]] and [[b#^blk]]
ledger [[revolut]] and [[nope]] and [[Йога]]
[[#Local]]
## Local
";
const B: &str = "# B\n```sh\n# Second\n```\n## Second\nline ^blk\n[[Дар]]\n";
// Й written decomposed (И + combining breve), as some tools store it.
const YOGA_NFD: &str = "\u{0438}\u{0306}ога.md";

struct Vault(PathBuf);

impl Vault {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir()
            .join(format!("plc-lsp-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = fs::canonicalize(&dir).unwrap();
        let files: [(&str, &str); 6] = [
            ("notes/a.md", A),
            ("notes/b.md", B),
            ("notes/me/дар.md", "дар — a novel\n"),
            (&format!("notes/{YOGA_NFD}"), ""),
            (".plc/config", "[accounts]\nrevolut\n"),
            (".git/hidden.md", "[[дар]]\n"),
        ];
        for (rel, text) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Vault(root)
    }

    fn uri(&self, rel: &str) -> String {
        Url::from_file_path(self.0.join(rel)).unwrap().to_string()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Lsp {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    next: i64,
    server_requests: Vec<String>,
    init: Value,
}

impl Lsp {
    fn start(vault: &Vault, utf8: bool, watch: bool) -> Self {
        let mut cmd = Self::command(&vault.0);
        cmd.env("PALACE_DIR", &vault.0);
        Self::spawn(cmd, utf8, watch)
    }

    /// The server with `home` as `$HOME`, cut off from the caller's
    /// `PALACE_DIR` and `PLC_HOME`.
    fn command(home: &Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-lsp"));
        cmd.env("HOME", home)
            .env_remove("PALACE_DIR")
            .env_remove("PLC_HOME");
        cmd
    }

    fn spawn(mut cmd: Command, utf8: bool, watch: bool) -> Self {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut lsp = Lsp {
            child,
            stdin,
            out,
            next: 0,
            server_requests: Vec::new(),
            init: Value::Null,
        };
        let encodings = if utf8 {
            json!(["utf-8", "utf-16"])
        } else {
            json!([])
        };
        lsp.init = lsp.request(
            "initialize",
            json!({
                "capabilities": {
                    "general": { "positionEncodings": encodings },
                    "workspace": {
                        "workspaceEdit": {
                            "documentChanges": true,
                            "resourceOperations": ["rename"]
                        },
                        "semanticTokens": { "refreshSupport": watch },
                        "didChangeWatchedFiles": {
                            "dynamicRegistration": watch,
                            "relativePatternSupport": watch
                        }
                    }
                }
            }),
        );
        lsp.notify("initialized", json!({}));
        lsp
    }

    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len())
            .unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut len = 0;
        loop {
            let mut header = String::new();
            assert!(self.out.read_line(&mut header).unwrap() > 0, "EOF");
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some(n) = header.strip_prefix("Content-Length: ") {
                len = n.parse().unwrap();
            }
        }
        let mut body = vec![0; len];
        self.out.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(
            json!({"jsonrpc": "2.0", "method": method, "params": params}),
        );
    }

    /// Send a request and return its result, answering any request the
    /// server makes meanwhile with `null`.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let msg = self.answer(method, params);
        assert!(msg.get("error").is_none(), "{method}: {msg}");
        msg["result"].clone()
    }

    /// [`Lsp::request`], but the whole answer, which may be an error.
    fn answer(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params
        }));
        loop {
            let msg = self.recv();
            if let Some(m) = msg.get("method").and_then(Value::as_str) {
                if let Some(rid) = msg.get("id") {
                    self.server_requests.push(m.to_string());
                    let reply =
                        json!({"jsonrpc": "2.0", "id": rid, "result": null});
                    self.send(reply);
                }
                continue;
            }
            if msg["id"] == json!(id) {
                return msg;
            }
        }
    }

    fn open(&mut self, uri: &str, text: &str) {
        let doc = json!({
            "uri": uri, "languageId": "markdown", "version": 1, "text": text
        });
        self.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    }

    fn at(&mut self, method: &str, uri: &str, pos: (u32, u32)) -> Value {
        let mut params = json!({
            "textDocument": { "uri": uri },
            "position": { "line": pos.0, "character": pos.1 },
        });
        if method == "textDocument/references" {
            params["context"] = json!({ "includeDeclaration": false });
        }
        self.request(method, params)
    }
}

impl Drop for Lsp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Line and UTF-16 column just inside the first `needle` in `text`.
fn inside(text: &str, needle: &str) -> (u32, u32) {
    let at = text.find(needle).unwrap() + 2;
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..line_start].matches('\n').count() as u32;
    (line, text[line_start..at].encode_utf16().count() as u32)
}

fn targets(result: &Value) -> Vec<(String, u64)> {
    let mut out: Vec<_> = result
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let uri = l["uri"].as_str().unwrap().to_string();
            (uri, l["range"]["start"]["line"].as_u64().unwrap())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn definition_resolves_notes_anchors_and_ledger() {
    let vault = Vault::new("def");
    let mut lsp = Lsp::start(&vault, false, false);
    let a = vault.uri("notes/a.md");
    let mut gd =
        |needle| lsp.at("textDocument/definition", &a, inside(A, needle));

    assert_eq!(targets(&gd("[[Дар]]")), [(vault.uri("notes/me/дар.md"), 0)]);
    assert_eq!(targets(&gd("[[b#Second")), [(vault.uri("notes/b.md"), 4)]);
    assert_eq!(targets(&gd("[[b#^blk")), [(vault.uri("notes/b.md"), 5)]);
    assert_eq!(targets(&gd("[[revolut")), [(vault.uri(".plc/config"), 1)]);
    let yoga = vault.uri(&format!("notes/{YOGA_NFD}"));
    assert_eq!(targets(&gd("[[Йога")), [(yoga, 0)]);
    assert_eq!(targets(&gd("[[#Local")), [(a.clone(), 4)]);
    assert_eq!(gd("[[nope"), Value::Null);
    assert_eq!(lsp.at("textDocument/definition", &a, (0, 1)), Value::Null);
}

#[test]
fn vault_from_plcrc_without_palace_dir() {
    let vault = Vault::new("rc");
    let home = Vault(vault.0.with_extension("home"));
    let rc = format!("vault = {}\nsign = isg\n", vault.0.display());
    fs::create_dir_all(home.0.join(".plc")).unwrap();
    fs::write(home.0.join(".plc/.plcrc"), rc).unwrap();
    let mut lsp = Lsp::spawn(Lsp::command(&home.0), false, false);
    let a = vault.uri("notes/a.md");
    let gd = lsp.at("textDocument/definition", &a, inside(A, "[[Дар]]"));
    assert_eq!(targets(&gd), [(vault.uri("notes/me/дар.md"), 0)]);
}

#[test]
fn references_on_a_link_and_backlinks_of_a_note() {
    let vault = Vault::new("refs");
    let mut lsp = Lsp::start(&vault, false, false);
    let a = vault.uri("notes/a.md");
    let want = [(a.clone(), 1), (vault.uri("notes/b.md"), 6)];

    let on_link = lsp.at("textDocument/references", &a, inside(A, "[[Дар]]"));
    assert_eq!(targets(&on_link), want);

    let dar = vault.uri("notes/me/дар.md");
    lsp.open(&dar, "дар — a novel\n");
    let backlinks = lsp.at("textDocument/references", &dar, (0, 0));
    assert_eq!(targets(&backlinks), want);

    let with_decl = lsp.request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": dar },
            "position": { "line": 0, "character": 0 },
            "context": { "includeDeclaration": true }
        }),
    );
    assert_eq!(targets(&with_decl).len(), 3);
}

#[test]
fn completion_offers_notes_and_ledger_in_utf8() {
    let vault = Vault::new("comp");
    let mut lsp = Lsp::start(&vault, true, false);
    assert_eq!(lsp.init["capabilities"]["positionEncoding"], "utf-8");

    let new = vault.uri("notes/new.md");
    lsp.open(&new, "x [[да\n");
    let items = lsp.at("textDocument/completion", &new, (0, 8));
    let items = items.as_array().unwrap();
    let dar = items.iter().find(|i| i["label"] == "дар").unwrap();
    assert_eq!(dar["textEdit"]["newText"], "дар]]");
    assert_eq!(dar["textEdit"]["range"]["start"]["character"], 4);
    assert_eq!(dar["detail"], "notes/me/дар.md");
    let revolut = items.iter().find(|i| i["label"] == "revolut").unwrap();
    assert_eq!(revolut["detail"], "account");

    let resolved = lsp.request("completionItem/resolve", dar.clone());
    let doc = resolved["documentation"]["value"].as_str().unwrap();
    assert!(doc.contains("a novel"), "{doc}");

    lsp.open(&new, "x [[да]]\n");
    let items = lsp.at("textDocument/completion", &new, (0, 8));
    let items = items.as_array().unwrap();
    let dar = items.iter().find(|i| i["label"] == "дар").unwrap();
    assert_eq!(dar["textEdit"]["newText"], "дар");

    let closed = lsp.at("textDocument/completion", &new, (0, 12));
    assert_eq!(closed, Value::Null);
}

fn labels(items: &Value) -> Vec<String> {
    let items = items.as_array().unwrap().iter();
    items
        .map(|i| i["label"].as_str().unwrap().to_string())
        .collect()
}

fn file_event(lsp: &mut Lsp, uri: String, kind: u8) {
    let event = json!({ "uri": uri, "type": kind });
    lsp.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [event] }),
    );
}

#[test]
fn file_events_keep_a_watching_index_fresh() {
    let vault = Vault::new("watch");
    let mut lsp = Lsp::start(&vault, false, true);
    let scratch = vault.uri("notes/scratch.md");
    lsp.open(&scratch, "[[late]] [[\n");
    let complete = |lsp: &mut Lsp| {
        labels(&lsp.at("textDocument/completion", &scratch, (0, 11)))
    };

    fs::write(vault.0.join("notes/fresh.md"), "").unwrap();
    file_event(&mut lsp, vault.uri("notes/fresh.md"), 1);
    assert!(complete(&mut lsp).contains(&"fresh".into()));

    fs::remove_file(vault.0.join("notes/fresh.md")).unwrap();
    file_event(&mut lsp, vault.uri("notes/fresh.md"), 3);
    assert!(!complete(&mut lsp).contains(&"fresh".into()));

    fs::write(vault.0.join(".plc/config"), "[accounts]\nmonzo\n").unwrap();
    file_event(&mut lsp, vault.uri(".plc/config"), 2);
    let names = complete(&mut lsp);
    assert!(
        names.contains(&"monzo".into()) && !names.contains(&"revolut".into())
    );

    // Unannounced files stay unseen: the watcher is trusted, no rescan.
    fs::write(vault.0.join("notes/late.md"), "").unwrap();
    let gd = lsp.at("textDocument/definition", &scratch, (0, 3));
    assert_eq!(gd, Value::Null);

    let registered = "client/registerCapability".to_string();
    assert!(lsp.server_requests.contains(&registered));
}

#[test]
fn the_config_is_read_from_the_state_dir_of_the_name_given() {
    let vault = Vault::new("state");
    let home = Vault(vault.0.with_extension("home"));
    fs::create_dir_all(home.0.join(".plc/palace")).unwrap();
    std::os::unix::fs::symlink(&vault.0, home.0.join("palace")).unwrap();
    let config = home.0.join(".plc/palace/ledger.conf");
    fs::write(&config, "\n\n[accounts]\nrevolut\n").unwrap();
    let mut cmd = Lsp::command(&home.0);
    cmd.env("PALACE_DIR", home.0.join("palace"));
    let mut lsp = Lsp::spawn(cmd, false, true);
    let a = vault.uri("notes/a.md");
    let gd = |lsp: &mut Lsp, needle| {
        targets(&lsp.at("textDocument/definition", &a, inside(A, needle)))
    };
    let uri = home.uri(".plc/palace/ledger.conf");
    assert_eq!(gd(&mut lsp, "[[revolut"), [(uri.clone(), 3)]);

    fs::write(&config, "[accounts]\nnope\n").unwrap();
    file_event(&mut lsp, uri.clone(), 2);
    assert_eq!(gd(&mut lsp, "[[nope"), [(uri.clone(), 1)]);

    // With no event, opening a note is enough.
    fs::write(&config, "[accounts]\nrevolut\n").unwrap();
    lsp.open(&a, A);
    assert_eq!(gd(&mut lsp, "[[revolut"), [(uri, 1)]);
}

#[test]
fn a_blind_index_rescans_on_a_definition_miss() {
    let vault = Vault::new("blind");
    let mut lsp = Lsp::start(&vault, false, false);
    let scratch = vault.uri("notes/scratch.md");
    lsp.open(&scratch, "[[late]]\n");
    assert_eq!(
        lsp.at("textDocument/definition", &scratch, (0, 3)),
        Value::Null
    );

    fs::write(vault.0.join("notes/late.md"), "").unwrap();
    let gd = lsp.at("textDocument/definition", &scratch, (0, 3));
    assert_eq!(targets(&gd), [(vault.uri("notes/late.md"), 0)]);
    assert!(lsp.server_requests.is_empty());
}

#[test]
fn bare_links_resolve_and_complete() {
    let vault = Vault::new("bare");
    fs::write(vault.0.join("notes/two words.md"), "").unwrap();
    let mut lsp = Lsp::start(&vault, true, false);
    let new = vault.uri("notes/new.md");
    let text = "@b#Second @дар\n$ -1 EUR @revolut #re\n@tw\n# re\n";
    lsp.open(&new, text);
    let gd = lsp.at("textDocument/definition", &new, (0, 3));
    assert_eq!(targets(&gd), [(vault.uri("notes/b.md"), 4)]);
    let gd = lsp.at("textDocument/definition", &new, (1, 12));
    assert_eq!(targets(&gd), [(vault.uri(".plc/config"), 1)]);
    let refs = lsp.at("textDocument/references", &new, (0, 12));
    assert!(targets(&refs).contains(&(new.clone(), 0)));

    let mut edit = |pos, label: &str| {
        let items = lsp.at("textDocument/completion", &new, pos);
        let mut items = items.as_array().unwrap().clone().into_iter();
        let item = items.find(|i| i["label"] == label).unwrap();
        let start = item["textEdit"]["range"]["start"]["character"].clone();
        (item["textEdit"]["newText"].clone(), start, item["filterText"].clone())
    };
    let want = (json!("#revolut"), json!(18), json!("#revolut"));
    assert_eq!(edit((1, 21), "revolut"), want);
    let want = (json!("[[two words]]"), json!(0), json!("@two words"));
    assert_eq!(edit((2, 3), "two words"), want);
    let heading = lsp.at("textDocument/completion", &new, (3, 1));
    assert_eq!(heading, Value::Null);
}

#[test]
fn tokens_mark_the_links_that_resolve() {
    let vault = Vault::new("tokens");
    let mut lsp = Lsp::start(&vault, false, true);
    let new = vault.uri("notes/new.md");
    let text = "дар @дар @john [[b|x]]\n`@b`\n$ -1 EUR @revolut #nope\n";
    lsp.open(&new, text);
    let ask = json!({ "textDocument": { "uri": new } });
    let method = "textDocument/semanticTokens/full";
    let got = lsp.request(method, ask.clone());
    let want = json!([0, 4, 4, 0, 0, 0, 11, 7, 0, 0, 2, 9, 8, 0, 0]);
    assert_eq!(got["data"], want);

    fs::write(vault.0.join("notes/john.md"), "").unwrap();
    file_event(&mut lsp, vault.uri("notes/john.md"), 1);
    let got = lsp.request(method, ask);
    let want = json!([0, 5, 5, 0, 0]);
    assert_eq!(got["data"].as_array().unwrap()[5..10], want.as_array().unwrap()[..]);
}

#[test]
fn a_burst_of_file_events_does_not_hang() {
    let vault = Vault::new("burst");
    let mut lsp = Lsp::start(&vault, false, true);
    for _ in 0..300 {
        file_event(&mut lsp, vault.uri("notes/b.md"), 2);
    }
    let ask = json!({ "textDocument": { "uri": vault.uri("notes/b.md") } });
    let got = lsp.request("textDocument/semanticTokens/full", ask);
    assert_eq!(got["data"].as_array().unwrap().len(), 5);
}

fn rename(lsp: &mut Lsp, uri: &str, pos: (u32, u32), name: &str) -> Value {
    lsp.answer(
        "textDocument/rename",
        json!({
            "textDocument": { "uri": uri },
            "position": { "line": pos.0, "character": pos.1 },
            "newName": name,
        }),
    )
}

#[test]
fn a_rename_edits_every_link_then_moves_the_file() {
    let vault = Vault::new("rename");
    let mut lsp = Lsp::start(&vault, false, false);
    let (a, b) = (vault.uri("notes/a.md"), vault.uri("notes/b.md"));
    // What is open wins over the disk, and is counted in UTF-16.
    lsp.open(&b, "дар @Дар, `@дар`\n");
    let at = inside(A, "[[Дар]]");

    let ready = lsp.at("textDocument/prepareRename", &a, at);
    assert_eq!(ready["placeholder"], "дар");
    assert_eq!(ready["range"]["start"], json!({"line": 1, "character": 4}));

    let got = rename(&mut lsp, &a, at, "речь");
    let edit = |line, from, to, text| {
        json!({
            "range": {
                "start": { "line": line, "character": from },
                "end": { "line": line, "character": to },
            },
            "newText": text,
        })
    };
    let change = |uri: &str, edit: Value| {
        json!({
            "textDocument": { "uri": uri, "version": null },
            "edits": [edit],
        })
    };
    let want = json!([
        change(&a, edit(1, 4, 11, "[[речь]]")),
        change(&b, edit(0, 4, 8, "@речь")),
        {
            "kind": "rename",
            "oldUri": vault.uri("notes/me/дар.md"),
            "newUri": vault.uri("notes/me/речь.md"),
        },
    ]);
    assert_eq!(got["result"]["documentChanges"], want, "{got}");
}

#[test]
fn a_rename_off_a_link_is_of_the_note_and_may_be_refused() {
    let vault = Vault::new("rename-own");
    let mut lsp = Lsp::start(&vault, false, false);
    let a = vault.uri("notes/a.md");
    let ready = lsp.at("textDocument/prepareRename", &a, (0, 1));
    assert_eq!(ready["placeholder"], "a");
    let got = rename(&mut lsp, &a, (0, 1), "b");
    let why = got["error"]["message"].as_str().unwrap();
    assert!(why.ends_with("notes/b.md is there already"), "{why}");
    let on_none = inside(A, "[[nope]]");
    let ready = lsp.at("textDocument/prepareRename", &a, on_none);
    assert_eq!(ready, Value::Null);
}

#[test]
fn a_rename_edits_what_is_open_however_its_uri_is_spelled() {
    let vault = Vault::new("rename-uri");
    let link = Vault(vault.0.with_extension("link"));
    let _ = fs::remove_file(&link.0);
    std::os::unix::fs::symlink(&vault.0, &link.0).unwrap();
    for name in ["a+b.md", "a [b].md", "n.md"] {
        fs::write(vault.0.join("notes").join(name), "@дар\n").unwrap();
    }
    let dir = vault.uri("notes");
    let uris = [
        format!("{dir}/a%2Bb.md"),
        format!("{dir}/a%20%5b%62%5d.md"),
        link.uri("notes/n.md"),
    ];
    let mut lsp = Lsp::start(&vault, false, false);
    for uri in &uris {
        lsp.open(uri, "unsaved\n@дар\n");
    }
    let got = rename(&mut lsp, &uris[0], (1, 2), "речь");
    let changes = got["result"]["documentChanges"].as_array().unwrap();
    for uri in &uris {
        let of = |c: &&Value| c["textDocument"]["uri"] == json!(uri);
        let change = changes.iter().find(of).unwrap_or_else(|| {
            panic!("no {uri}: {got}")
        });
        assert_eq!(change["edits"][0]["range"]["start"]["line"], 1, "{uri}");
    }
    let _ = fs::remove_file(&link.0);
}

/// The line each edit of a rename at `uri` starts on, by its URI.
fn edited(lsp: &mut Lsp, uri: &str, pos: (u32, u32)) -> Vec<(String, u64)> {
    let got = rename(lsp, uri, pos, "речь");
    let changes = got["result"]["documentChanges"].as_array();
    let changes = changes.unwrap_or_else(|| panic!("{got}")).iter();
    let edits = changes.filter(|c| c.get("edits").is_some());
    let line = |c: &Value| c["edits"][0]["range"]["start"]["line"].as_u64();
    edits
        .map(|c| {
            let uri = c["textDocument"]["uri"].as_str().unwrap();
            (uri.to_string(), line(c).unwrap())
        })
        .collect()
}

#[test]
fn a_note_open_twice_is_edited_only_while_both_agree() {
    let vault = Vault::new("rename-twice");
    fs::write(vault.0.join("notes/a+b.md"), "@дар\n").unwrap();
    let one = vault.uri("notes/a+b.md");
    let two = one.replace('+', "%2B");
    let mut lsp = Lsp::start(&vault, false, false);
    lsp.open(&one, "unsaved\n@дар\n");
    lsp.open(&two, "@дар\n");
    let got = rename(&mut lsp, &one, (1, 2), "речь");
    let why = got["error"]["message"].as_str().unwrap();
    assert!(why.contains("is open twice"), "{why}");
    let doc = json!({ "textDocument": { "uri": two } });
    lsp.notify("textDocument/didClose", doc);
    let edits = edited(&mut lsp, &one, (1, 2));
    assert!(edits.contains(&(one.clone(), 1)), "{edits:?}");
}

#[test]
fn a_note_in_a_dir_made_after_it_was_opened_is_found() {
    let vault = Vault::new("rename-late");
    let link = Vault(vault.0.with_extension("late"));
    let _ = fs::remove_file(&link.0);
    std::os::unix::fs::symlink(&vault.0, &link.0).unwrap();
    let uri = link.uri("notes/sub/n.md");
    let mut lsp = Lsp::start(&vault, false, false);
    lsp.open(&uri, "unsaved\n@дар\n");
    lsp.at("textDocument/definition", &uri, (0, 0));
    fs::create_dir(vault.0.join("notes/sub")).unwrap();
    fs::write(vault.0.join("notes/sub/n.md"), "@дар\n").unwrap();
    let edits = edited(&mut lsp, &uri, (1, 2));
    let _ = fs::remove_file(&link.0);
    assert!(edits.contains(&(uri, 1)), "{edits:?}");
}

#[test]
fn a_note_open_by_a_symlink_to_it_stays_in_the_vault() {
    let vault = Vault::new("rename-link");
    let home = Vault(vault.0.with_extension("home"));
    fs::create_dir_all(&home.0).unwrap();
    let link = home.0.join("b.md");
    std::os::unix::fs::symlink(vault.0.join("notes/b.md"), &link).unwrap();
    let mut lsp = Lsp::start(&vault, false, false);
    lsp.open(&home.uri("b.md"), B);
    let got = rename(&mut lsp, &home.uri("b.md"), (0, 0), "c");
    let why = got["error"]["message"].as_str().unwrap();
    assert!(why.contains("is a symlink"), "{why}");
}
