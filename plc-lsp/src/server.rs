//! `Backend` translates LSP requests into questions for the [`Vault`]. It
//! owns when the vault is built (once, on first need), patched (buffers,
//! watched files) and rebuilt (a `gd` miss), and nothing else.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use dashmap::DashMap;
use plc_core::complete::Opened;
use plc_core::settings::Kind;
use plc_core::rename::{self, Rename};
use plc_core::{
    fold_name, kind, links, normalize_target, notes, rc, vault::palace_dir,
};
use serde_json::Value;
use tokio::sync::OnceCell;
use tower_lsp::jsonrpc::{Error, Result};
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};

use crate::pos::{Encoding, LineIndex};
use crate::vault::{find_anchor, line_location, real, Target, Vault};

const WATCH_ID: &str = "plc-watch";
const PREVIEW_LINES: usize = 12;
/// The one semantic token: a link that leads somewhere.
const LINK: SemanticTokenType = SemanticTokenType::new("link");

struct Setup {
    root: Option<PathBuf>,
    enc: Encoding,
    watch: bool,
    /// Whether it can watch a dir outside the workspace.
    watch_outside: bool,
    /// Whether the client re-asks for tokens when told to.
    refresh: bool,
    /// Whether it can rename a file as part of an edit.
    moves: bool,
}

pub struct Backend {
    client: Client,
    setup: OnceLock<Setup>,
    vault: OnceCell<RwLock<Vault>>,
    /// Open buffers, by URI. Their text wins over what is on disk.
    docs: DashMap<Url, String>,
    /// Set once the client accepted our file watchers.
    watching: AtomicBool,
}

fn file_path(uri: &Url) -> Option<PathBuf> {
    uri.to_file_path().ok().map(|p| real(&p))
}

fn workspace_root(p: &InitializeParams) -> Option<PathBuf> {
    let folder = p.workspace_folders.as_ref().and_then(|f| f.first());
    #[allow(deprecated)]
    let uri = folder.map(|f| &f.uri).or(p.root_uri.as_ref())?;
    uri.to_file_path().ok()
}

impl Backend {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            setup: OnceLock::new(),
            vault: OnceCell::new(),
            docs: DashMap::new(),
            watching: AtomicBool::new(false),
        }
    }

    fn enc(&self) -> Encoding {
        self.setup.get().map_or(Encoding::Utf16, |s| s.enc)
    }

    /// The vault, built on first use; `None` when no vault was found.
    async fn vault(&self) -> Option<&RwLock<Vault>> {
        let setup = self.setup.get()?;
        let root = setup.root.clone()?;
        let enc = setup.enc;
        let vault = self
            .vault
            .get_or_init(|| async move {
                let load = move || Vault::load(&root, enc);
                let vault = tokio::task::spawn_blocking(load).await;
                RwLock::new(vault.expect("vault load panicked"))
            })
            .await;
        Some(vault)
    }

    /// Rebuild from disk, then lay the open buffers back over it.
    async fn rescan(&self) {
        let Some(lock) = self.vault().await else {
            return;
        };
        let (root, enc) = {
            let v = lock.read().unwrap();
            (v.given().to_path_buf(), v.encoding())
        };
        let load = move || Vault::load(&root, enc);
        let Ok(mut fresh) = tokio::task::spawn_blocking(load).await else {
            return;
        };
        for doc in self.docs.iter() {
            if let Some(path) = file_path(doc.key()) {
                if fresh.is_note(&path) {
                    fresh.upsert(&path, doc.value());
                }
            }
        }
        *lock.write().unwrap() = fresh;
    }

    /// The text of `path`: its open buffer, else the file.
    fn text_of(&self, path: &Path) -> Option<String> {
        let is_it = |uri: &Url| file_path(uri).as_deref() == Some(path);
        let open = self.docs.iter().find(|doc| is_it(doc.key()));
        let text = open.map(|doc| doc.value().clone());
        text.or_else(|| fs::read_to_string(path).ok())
    }

    /// The URI and text of each open note by its real path: clients differ
    /// in what they escape, and may reach the vault by a symlink. One open
    /// twice has to hold one text, or an edit would spoil the other.
    fn open_notes(&self) -> Result<HashMap<PathBuf, (Url, String)>> {
        let mut open: HashMap<PathBuf, (Url, String)> = HashMap::new();
        for doc in self.docs.iter() {
            let Some(path) = file_path(doc.key()) else {
                continue;
            };
            let other = open.get(&path).map(|(_, text)| text);
            if other.is_some_and(|text| text != doc.value()) {
                let path = path.display();
                let what = format!("{path} is open twice, save it first");
                return Err(Error::invalid_params(what));
            }
            open.insert(path, (doc.key().clone(), doc.value().clone()));
        }
        Ok(open)
    }

    /// Re-index the note at `uri` from its buffer (if open) or from disk.
    async fn refresh(&self, uri: &Url) {
        let Some(path) = file_path(uri) else { return };
        let Some(lock) = self.vault().await else {
            return;
        };
        let mut v = lock.write().unwrap();
        if !v.is_note(&path) {
            return;
        }
        let text = self.docs.get(uri).map(|doc| doc.clone());
        match text.or_else(|| self.text_of(&path)) {
            Some(text) => v.upsert(&path, &text),
            None => v.remove(&path),
        }
    }

    /// The document text at `uri` and the byte offset of `pos` in it.
    fn locate(&self, uri: &Url, pos: Position) -> Option<(String, usize)> {
        let text = match self.docs.get(uri) {
            Some(doc) => doc.clone(),
            None => fs::read_to_string(uri.to_file_path().ok()?).ok()?,
        };
        let offset = LineIndex::new(&text, self.enc()).offset(pos);
        Some((text, offset))
    }

    fn definitions(
        &self,
        v: &Vault,
        inner: &str,
        from: &Path,
    ) -> Vec<Location> {
        match v.resolve(inner, from) {
            Target::Notes(notes) => notes
                .into_iter()
                .filter_map(|(path, anchor)| {
                    let line = anchor
                        .and_then(|a| find_anchor(&self.text_of(path)?, &a));
                    line_location(path, line.unwrap_or(0))
                })
                .collect(),
            Target::Declaration(d) => {
                line_location(&v.config_path(), d.line as u32)
                    .into_iter()
                    .collect()
            }
            Target::Missing => Vec::new(),
        }
    }

    /// The note a rename at `at` is of: the one the link there leads to, else
    /// the one open. With it, what of the text the new name replaces.
    async fn renamed(
        &self,
        at: &TextDocumentPositionParams,
    ) -> Result<(PathBuf, Range)> {
        let uri = &at.text_document.uri;
        let none = || Error::invalid_params("no note here");
        let (text, offset) =
            self.locate(uri, at.position).ok_or_else(none)?;
        let from = file_path(uri).ok_or_else(none)?;
        let lock = self.vault().await.ok_or_else(none)?;
        let v = lock.read().unwrap();
        let on_link = links(&text).find(|l| l.range.contains(&offset));
        let Some(link) = on_link else {
            let here = Range::new(at.position, at.position);
            return v.is_note(&from).then_some((from, here)).ok_or_else(none);
        };
        let Target::Notes(found) = v.resolve(link.inner, &from) else {
            let what = format!("no note is named {}", link.inner);
            return Err(Error::invalid_params(what));
        };
        let idx = LineIndex::new(&text, self.enc());
        let range = Range::new(
            idx.position(link.range.start),
            idx.position(link.range.end),
        );
        let path = found.first().ok_or_else(none)?.0.to_path_buf();
        Ok((path, range))
    }

    /// `plan` for the client to apply, the links first: the file they may
    /// be in moves last.
    fn edit_of(
        &self,
        plan: &Rename,
        open: &HashMap<PathBuf, (Url, String)>,
    ) -> Option<WorkspaceEdit> {
        let uri_of = |path: &Path| match open.get(path) {
            Some((uri, _)) => Some(uri.clone()),
            None => Url::from_file_path(path).ok(),
        };
        let mut all = Vec::new();
        for change in &plan.changes {
            let idx = LineIndex::new(&change.old, self.enc());
            let edits = change.edits.iter().map(|edit| {
                let range = Range::new(
                    idx.position(edit.range.start),
                    idx.position(edit.range.end),
                );
                OneOf::Left(TextEdit::new(range, edit.text.clone()))
            });
            all.push(DocumentChangeOperation::Edit(TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier {
                    uri: uri_of(&change.path)?,
                    version: None,
                },
                edits: edits.collect(),
            }));
        }
        let old_uri = uri_of(&plan.from)?;
        let to = old_uri.to_file_path().ok()?;
        let to = to.with_file_name(plan.to.file_name()?);
        let moved = ResourceOp::Rename(RenameFile {
            old_uri,
            new_uri: Url::from_file_path(to).ok()?,
            options: None,
            annotation_id: None,
        });
        all.push(DocumentChangeOperation::Op(moved));
        Some(WorkspaceEdit {
            document_changes: Some(DocumentChanges::Operations(all)),
            ..Default::default()
        })
    }

    async fn register_watchers(&self) {
        let inside = ["**/*.md", "**/.plc/config"]
            .map(|glob| GlobPattern::String(glob.into()));
        let can = self.setup.get().is_some_and(|s| s.watch_outside);
        // The home, as the vault's own dir there may be yet to come.
        let home = rc::home().ok().filter(|dir| can && dir.is_dir());
        let outside = home.and_then(|dir| {
            Some(GlobPattern::Relative(RelativePattern {
                base_uri: OneOf::Right(Url::from_directory_path(dir).ok()?),
                pattern: "*/{ledger.conf,config}".into(),
            }))
        });
        let watchers = inside
            .into_iter()
            .chain(outside)
            .map(|glob_pattern| FileSystemWatcher { glob_pattern, kind: None })
            .collect();
        let options = DidChangeWatchedFilesRegistrationOptions { watchers };
        let registration = Registration {
            id: WATCH_ID.into(),
            method: "workspace/didChangeWatchedFiles".into(),
            register_options: serde_json::to_value(options).ok(),
        };
        let registered =
            self.client.register_capability(vec![registration]).await;
        match registered {
            Ok(()) => self.watching.store(true, Ordering::Relaxed),
            Err(e) => {
                let msg = format!("plc-lsp: file watching unavailable: {e}");
                self.client.log_message(MessageType::WARNING, msg).await;
            }
        }
    }
}

/// A token for each link of `text`, the note at `from`, that resolves.
fn link_tokens(
    v: &Vault,
    text: &str,
    from: &Path,
    enc: Encoding,
) -> Vec<SemanticToken> {
    let idx = LineIndex::new(text, enc);
    let mut last = Position::new(0, 0);
    let mut out = Vec::new();
    for link in links(text) {
        let written = &text[link.range.clone()];
        let missing = matches!(v.resolve(link.inner, from), Target::Missing);
        // A token can't span lines, nor can a real link.
        if missing || written.contains('\n') {
            continue;
        }
        let at = idx.position(link.range.start);
        let delta_line = at.line - last.line;
        let from_col = if delta_line == 0 { last.character } else { 0 };
        out.push(SemanticToken {
            delta_line,
            delta_start: at.character - from_col,
            length: enc.len(written),
            token_type: 0,
            token_modifiers_bitset: 0,
        });
        last = at;
    }
    out
}

fn completion_items(
    v: &Vault,
    range: Range,
    open: Opened,
) -> Vec<CompletionItem> {
    let edit = |name: &str| {
        let text = open.written(name);
        Some(CompletionTextEdit::Edit(TextEdit::new(range, text)))
    };
    // Clients match it against the text replaced, which holds the sigil.
    let filter = |name: &str| open.sigil().map(|c| format!("{c}{name}"));
    let notes = v.notes().map(|(path, note)| {
        let rel = path.strip_prefix(v.root()).unwrap_or(path);
        CompletionItem {
            label: note.stem.clone(),
            kind: Some(CompletionItemKind::FILE),
            detail: Some(rel.display().to_string()),
            filter_text: filter(&note.stem),
            text_edit: edit(&note.stem),
            data: Some(Value::String(path.display().to_string())),
            ..Default::default()
        }
    });
    let ledger = v.ledger().iter().map(|d| {
        let (kind, detail) = match d.kind {
            Kind::Account => (CompletionItemKind::ENUM_MEMBER, "account"),
            Kind::Category => (CompletionItemKind::VALUE, "category"),
        };
        CompletionItem {
            label: d.name.clone(),
            kind: Some(kind),
            detail: Some(detail.into()),
            filter_text: filter(&d.name),
            text_edit: edit(&d.name),
            ..Default::default()
        }
    });
    notes.chain(ledger).collect()
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(
        &self,
        p: InitializeParams,
    ) -> Result<InitializeResult> {
        let general = p.capabilities.general.as_ref();
        let offered = general.and_then(|g| g.position_encodings.as_deref());
        let enc = Encoding::negotiate(offered);
        let watched = p
            .capabilities
            .workspace
            .as_ref()
            .and_then(|w| w.did_change_watched_files);
        let watch =
            watched.and_then(|w| w.dynamic_registration).unwrap_or(false);
        let watch_outside = watched
            .and_then(|w| w.relative_pattern_support)
            .unwrap_or(false);
        let refresh = p
            .capabilities
            .workspace
            .as_ref()
            .and_then(|w| w.semantic_tokens.as_ref())
            .and_then(|s| s.refresh_support)
            .unwrap_or(false);
        let edits = p
            .capabilities
            .workspace
            .as_ref()
            .and_then(|w| w.workspace_edit.as_ref());
        let moves = edits.is_some_and(|e| {
            let can = e.resource_operations.as_deref().unwrap_or_default();
            e.document_changes == Some(true)
                && can.contains(&ResourceOperationKind::Rename)
        });
        let root = palace_dir()
            .ok()
            .filter(|d| d.is_dir())
            .or_else(|| workspace_root(&p));
        let _ = self.setup.set(Setup {
            root,
            enc,
            watch,
            watch_outside,
            refresh,
            moves,
        });

        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "plc-lsp".into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
            capabilities: ServerCapabilities {
                position_encoding: Some(enc.kind()),
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                rename_provider: moves.then(|| {
                    OneOf::Right(RenameOptions {
                        prepare_provider: Some(true),
                        work_done_progress_options: Default::default(),
                    })
                }),
                semantic_tokens_provider: Some(
                    SemanticTokensOptions {
                        legend: SemanticTokensLegend {
                            token_types: vec![LINK],
                            token_modifiers: Vec::new(),
                        },
                        full: Some(SemanticTokensFullOptions::Bool(true)),
                        ..Default::default()
                    }
                    .into(),
                ),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(
                        ["[", "@", "#", "~"].map(String::from).to_vec(),
                    ),
                    resolve_provider: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            },
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        if self.vault().await.is_none() {
            let msg = "plc-lsp: no vault (PALACE_DIR, .plcrc or workspace)";
            self.client.log_message(MessageType::WARNING, msg).await;
            return;
        }
        if self.setup.get().is_some_and(|s| s.watch) {
            self.register_watchers().await;
        }
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, p: DidOpenTextDocumentParams) {
        let uri = p.text_document.uri;
        self.docs.insert(uri.clone(), p.text_document.text);
        self.refresh(&uri).await;
        // Not every client can watch the config, outside the workspace.
        if let Some(lock) = self.vault().await {
            lock.write().unwrap().reload_ledger();
        }
    }

    async fn did_change(&self, p: DidChangeTextDocumentParams) {
        let uri = p.text_document.uri;
        let Some(change) = p.content_changes.into_iter().last() else {
            return;
        };
        self.docs.insert(uri.clone(), change.text);
        self.refresh(&uri).await;
    }

    async fn did_close(&self, p: DidCloseTextDocumentParams) {
        let uri = p.text_document.uri;
        self.docs.remove(&uri);
        self.refresh(&uri).await;
    }

    async fn did_change_watched_files(&self, p: DidChangeWatchedFilesParams) {
        let Some(lock) = self.vault().await else {
            return;
        };
        for change in p.changes {
            let path = file_path(&change.uri);
            let is_config = path
                .is_some_and(|path| lock.read().unwrap().is_config(&path));
            if is_config {
                lock.write().unwrap().reload_ledger();
            } else if !self.docs.contains_key(&change.uri) {
                self.refresh(&change.uri).await;
            }
        }
        // A note made or removed changes which links elsewhere resolve.
        if self.setup.get().is_some_and(|s| s.refresh) {
            // Awaited here, a burst of events would block its own replies.
            let client = self.client.clone();
            tokio::spawn(async move {
                let _ = client.semantic_tokens_refresh().await;
            });
        }
    }

    async fn semantic_tokens_full(
        &self,
        p: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        let uri = &p.text_document.uri;
        let start = Position::new(0, 0);
        let (Some((text, _)), Some(from), Some(lock)) =
            (self.locate(uri, start), file_path(uri), self.vault().await)
        else {
            return Ok(None);
        };
        let data =
            link_tokens(&lock.read().unwrap(), &text, &from, self.enc());
        let tokens = SemanticTokens { result_id: None, data };
        Ok(Some(tokens.into()))
    }

    async fn goto_definition(
        &self,
        p: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let at = p.text_document_position_params;
        let Some((text, offset)) =
            self.locate(&at.text_document.uri, at.position)
        else {
            return Ok(None);
        };
        let Some(link) = links(&text).find(|l| l.range.contains(&offset))
        else {
            return Ok(None);
        };
        let (Some(from), Some(lock)) =
            (file_path(&at.text_document.uri), self.vault().await)
        else {
            return Ok(None);
        };
        let mut found =
            self.definitions(&lock.read().unwrap(), link.inner, &from);
        // A tag like @ledger never resolves; with file events flowing
        // the index is current, so only a blind server pays for a rescan.
        if found.is_empty() && !self.watching.load(Ordering::Relaxed) {
            self.rescan().await;
            found = self.definitions(&lock.read().unwrap(), link.inner, &from);
        }
        Ok((!found.is_empty()).then_some(GotoDefinitionResponse::Array(found)))
    }

    async fn references(
        &self,
        p: ReferenceParams,
    ) -> Result<Option<Vec<Location>>> {
        let at = p.text_document_position;
        let uri = &at.text_document.uri;
        let (Some((text, offset)), Some(from), Some(lock)) = (
            self.locate(uri, at.position),
            file_path(uri),
            self.vault().await,
        ) else {
            return Ok(None);
        };
        let on_link = links(&text)
            .find(|l| l.range.contains(&offset))
            .map(|l| normalize_target(l.inner))
            .filter(|t| !t.is_empty());
        let Some(target) = on_link.or_else(|| {
            let name = from.file_name()?.to_str()?.strip_suffix(".md")?;
            Some(fold_name(name))
        }) else {
            return Ok(None);
        };
        let v = lock.read().unwrap();
        let mut found = Vec::new();
        if p.context.include_declaration {
            let notes = v.named(&target).iter();
            found.extend(notes.filter_map(|path| line_location(path, 0)));
        }
        found.extend(v.references(&target));
        Ok(Some(found))
    }

    async fn prepare_rename(
        &self,
        p: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        let Ok((path, range)) = self.renamed(&p).await else {
            return Ok(None);
        };
        let placeholder = notes::stem(&path).unwrap_or_default().to_string();
        Ok(Some(PrepareRenameResponse::RangeWithPlaceholder {
            range,
            placeholder,
        }))
    }

    async fn rename(&self, p: RenameParams) -> Result<Option<WorkspaceEdit>> {
        if !self.setup.get().is_some_and(|s| s.moves) {
            let what = "the editor can't rename files for plc-lsp";
            return Err(Error::invalid_params(what));
        }
        let (from, _) = self.renamed(&p.text_document_position).await?;
        // A link missed in a stale index would be left behind.
        let Some(lock) = self.vault().await else {
            return Ok(None);
        };
        let root = lock.read().unwrap().root().to_path_buf();
        let open = self.open_notes()?;
        // Moved there, the link would be a file of its own, or a dead one.
        let by_link = open.get(&from).and_then(|(uri, _)| {
            uri.to_file_path().ok().filter(|path| path.is_symlink())
        });
        if let Some(link) = by_link {
            let link = link.display();
            let what = format!("{link} is a symlink, open the note itself");
            return Err(Error::invalid_params(what));
        }
        let texts = notes::walk(&root).map(|path| {
            let text = match open.get(&path) {
                Some((_, text)) => text.clone(),
                None => fs::read_to_string(&path).unwrap_or_default(),
            };
            (path, text)
        });
        let plan =
            rename::plan(&root, kind::kinds(), &from, &p.new_name, texts)
                .map_err(Error::invalid_params)?;
        Ok(self.edit_of(&plan, &open))
    }

    async fn completion(
        &self,
        p: CompletionParams,
    ) -> Result<Option<CompletionResponse>> {
        let at = p.text_document_position;
        let Some((text, _)) = self.locate(&at.text_document.uri, at.position)
        else {
            return Ok(None);
        };
        let idx = LineIndex::new(&text, self.enc());
        let Some(open) = Opened::at(&text, idx.offset(at.position)) else {
            return Ok(None);
        };
        let Some(lock) = self.vault().await else {
            return Ok(None);
        };
        let range = Range::new(idx.position(open.start), at.position);
        let items = completion_items(&lock.read().unwrap(), range, open);
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn completion_resolve(
        &self,
        mut item: CompletionItem,
    ) -> Result<CompletionItem> {
        let Some(Value::String(path)) = &item.data else {
            return Ok(item);
        };
        if let Some(text) = self.text_of(Path::new(path)) {
            let head: Vec<&str> = text.lines().take(PREVIEW_LINES).collect();
            item.documentation =
                Some(Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: head.join("\n"),
                }));
        }
        Ok(item)
    }
}
