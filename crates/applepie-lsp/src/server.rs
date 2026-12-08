//! The ApplePie LSP server: a document cache feeding the static type checker
//! (`check_source`) and publishing `textDocument/publishDiagnostics`.
//!
//! Supported methods:
//!   - `initialize` / `initialized` / `shutdown` / `exit`
//!   - `textDocument/didOpen` / `didChange` (full sync) / `didSave` / `didClose`
//!   - `textDocument/hover`
//!
//! Everything else is answered with `MethodNotFound` (requests) or ignored
//! (notifications).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
use std::fs;

use serde_json::{json, Value};

use applepie_checker::{
    analyze_configured_snapshot, analyze_controlled, capture_configured_project,
    discover_project_manifest, load_project_config, Acceptance, Analysis, AnalysisLimits,
    AnalysisOptions, AnalysisOutcome, CancellationToken, ConfiguredProjectSnapshot,
    InterfacePolicy, ProjectAnalysis, PythonVersion,
};

use crate::diagnostics::{
    checker_to_lsp, checker_to_lsp_with_sources, position_at, position_to_offset,
};
use crate::jsonrpc::{
    read_message, write_message, Message, Notification, Request, Response, ResponseError,
};

const SERVER_NAME: &str = "applepie-lsp";
const DEFAULT_MAX_CACHED_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_MAX_CACHED_ANALYSES: usize = 256;

/// JSON-RPC error codes.
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const REQUEST_CANCELLED: i64 = -32800;

/// The result of handling one message without owning a process or transport.
#[derive(Debug)]
pub struct MessageResult {
    pub outgoing: Vec<Message>,
    /// The host should stop this session after receiving an `exit` notification.
    /// The library never exits the host process itself.
    pub should_exit: bool,
}

/// A transport-independent instruction produced by [`Server::receive`] or
/// [`Server::complete`]. Hosts decide where jobs run and how messages travel.
#[derive(Debug)]
pub enum ServerAction {
    Send(Message),
    Analyse(AnalysisJob),
    Cancel(JobId),
    Stop,
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq)]
pub struct JobId(u64);

impl JobId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug)]
enum AnalysisJobInput {
    Standalone {
        source: String,
        options: AnalysisOptions,
    },
    Configured {
        snapshot: ConfiguredProjectSnapshot,
        path: PathBuf,
    },
    ProjectFailure(String),
}

/// An owned analysis unit that an embedded host may execute on any worker.
/// Its execution never consults mutable server state or re-reads source files.
#[derive(Debug)]
pub struct AnalysisJob {
    id: JobId,
    uri: String,
    generation: u64,
    limits: AnalysisLimits,
    cancellation: CancellationToken,
    input: AnalysisJobInput,
}

impl AnalysisJob {
    pub const fn id(&self) -> JobId {
        self.id
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    pub fn execute(self) -> AnalysisCompletion {
        let output = match self.input {
            AnalysisJobInput::Standalone { source, options } => {
                let outcome =
                    analyze_controlled(&source, &options, &self.limits, &self.cancellation);
                CompletedAnalysis::Standalone {
                    source,
                    options,
                    outcome,
                }
            }
            AnalysisJobInput::Configured { snapshot, path } => {
                let outcome =
                    analyze_configured_snapshot(&snapshot, &self.limits, &self.cancellation);
                CompletedAnalysis::Configured {
                    snapshot,
                    path,
                    outcome,
                }
            }
            AnalysisJobInput::ProjectFailure(message) => CompletedAnalysis::ProjectFailure(message),
        };
        AnalysisCompletion {
            id: self.id,
            uri: self.uri,
            generation: self.generation,
            output,
        }
    }
}

#[derive(Debug)]
enum CompletedAnalysis {
    Standalone {
        source: String,
        options: AnalysisOptions,
        outcome: AnalysisOutcome<Analysis>,
    },
    Configured {
        snapshot: ConfiguredProjectSnapshot,
        path: PathBuf,
        outcome: AnalysisOutcome<ProjectAnalysis>,
    },
    ProjectFailure(String),
}

/// Owned worker result passed back to [`Server::complete`].
#[derive(Debug)]
pub struct AnalysisCompletion {
    id: JobId,
    uri: String,
    generation: u64,
    output: CompletedAnalysis,
}

impl AnalysisCompletion {
    pub const fn id(&self) -> JobId {
        self.id
    }

    fn hover_at(&self, line: u32, character: u32) -> Option<Value> {
        match &self.output {
            CompletedAnalysis::Standalone {
                source,
                outcome: AnalysisOutcome::Complete(analysis),
                ..
            } => render_hover(source, &analysis.types, line, character),
            CompletedAnalysis::Configured {
                snapshot,
                path,
                outcome: AnalysisOutcome::Complete(analysis),
            } => {
                let source = snapshot.source_for_path(path)?;
                let types = &analysis.files.iter().find(|file| file.path == *path)?.types;
                render_hover(source, types, line, character)
            }
            _ => None,
        }
    }
}

/// The server state: every open document's current text, keyed by URI.
#[derive(Debug, Clone)]
struct CachedStandaloneAnalysis {
    generation: u64,
    options: AnalysisOptions,
    analysis: Analysis,
}

#[derive(Debug, Clone)]
struct DocumentRecord {
    text: String,
    version: Option<i64>,
    generation: u64,
    cached: Option<CachedStandaloneAnalysis>,
    failed_generation: Option<u64>,
}

#[derive(Debug, Clone)]
struct CachedConfiguredAnalysis {
    generation: u64,
    path: PathBuf,
    project: Arc<CachedConfiguredProject>,
}

#[derive(Debug)]
struct CachedConfiguredProject {
    snapshot: ConfiguredProjectSnapshot,
    analysis: ProjectAnalysis,
}

#[derive(Debug)]
struct PendingAnalysis {
    uri: String,
    generation: u64,
    cancellation: CancellationToken,
}

#[derive(Debug)]
struct PendingHover {
    id: crate::jsonrpc::Id,
    uri: String,
    generation: u64,
    line: u32,
    character: u32,
}

#[derive(Debug)]
pub struct Server {
    documents: HashMap<String, DocumentRecord>,
    default_options: AnalysisOptions,
    limits: AnalysisLimits,
    next_generation: u64,
    analysis_runs: u64,
    configured_cache: HashMap<String, CachedConfiguredAnalysis>,
    configured_projects: Vec<Arc<CachedConfiguredProject>>,
    max_cached_bytes: usize,
    max_cached_analyses: usize,
    next_job_id: u64,
    pending: HashMap<JobId, PendingAnalysis>,
    pending_by_uri: HashMap<String, JobId>,
    pending_hovers: Vec<PendingHover>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            documents: HashMap::new(),
            default_options: AnalysisOptions::default(),
            limits: AnalysisLimits::default(),
            next_generation: 0,
            analysis_runs: 0,
            configured_cache: HashMap::new(),
            configured_projects: Vec::new(),
            max_cached_bytes: DEFAULT_MAX_CACHED_BYTES,
            max_cached_analyses: DEFAULT_MAX_CACHED_ANALYSES,
            next_job_id: 0,
            pending: HashMap::new(),
            pending_by_uri: HashMap::new(),
            pending_hovers: Vec::new(),
        }
    }
}

impl Server {
    pub fn new() -> Self {
        Self::default()
    }

    /// Freeze the current inputs for one open document and register an owned
    /// worker job. Starting a newer job for the same URI cooperatively cancels
    /// the older one; a late completion is ignored by [`Self::complete`].
    pub fn begin_analysis(&mut self, uri: &str) -> Option<AnalysisJob> {
        let generation = self.documents.get(uri)?.generation;
        self.cancel_pending_uri(uri);
        let cancellation = CancellationToken::new();
        let input = self.freeze_analysis_input(uri, &cancellation);

        self.next_job_id = self.next_job_id.saturating_add(1);
        let id = JobId(self.next_job_id);
        self.pending.insert(
            id,
            PendingAnalysis {
                uri: uri.to_string(),
                generation,
                cancellation: cancellation.clone(),
            },
        );
        self.pending_by_uri.insert(uri.to_string(), id);
        self.analysis_runs = self.analysis_runs.saturating_add(1);
        Some(AnalysisJob {
            id,
            uri: uri.to_string(),
            generation,
            limits: self.limits,
            cancellation,
            input,
        })
    }

    /// Accept an owned worker result if it still describes the current open
    /// document generation. Superseded, cancelled, closed, or reopened jobs
    /// cannot publish or populate a cache.
    pub fn complete(&mut self, completion: AnalysisCompletion) -> Vec<ServerAction> {
        let uri = completion.uri.clone();
        let generation = completion.generation;
        let hover_results = self
            .pending_hovers
            .iter()
            .filter(|hover| hover.uri == uri && hover.generation == generation)
            .map(|hover| {
                (
                    hover.id.clone(),
                    completion
                        .hover_at(hover.line, hover.character)
                        .unwrap_or(Value::Null),
                )
            })
            .collect::<Vec<_>>();
        let messages = self.finish_analysis(completion);
        if messages.is_empty() {
            return Vec::new();
        }

        let mut actions = messages
            .into_iter()
            .map(ServerAction::Send)
            .collect::<Vec<_>>();
        self.pending_hovers
            .retain(|hover| hover.uri != uri || hover.generation != generation);
        actions.extend(hover_results.into_iter().map(|(id, result)| {
            ServerAction::Send(Message::Response(Response {
                id,
                result: Some(result),
                error: None,
            }))
        }));
        actions
    }

    fn finish_analysis(&mut self, completion: AnalysisCompletion) -> Vec<Message> {
        let Some(pending) = self.pending.remove(&completion.id) else {
            return Vec::new();
        };
        if self.pending_by_uri.get(&pending.uri) == Some(&completion.id) {
            self.pending_by_uri.remove(&pending.uri);
        }
        let Some(document) = self.documents.get(&completion.uri) else {
            return Vec::new();
        };
        if pending.uri != completion.uri
            || pending.generation != completion.generation
            || document.generation != completion.generation
        {
            return Vec::new();
        }

        let uri = completion.uri;
        let generation = completion.generation;
        let failed = !matches!(
            &completion.output,
            CompletedAnalysis::Standalone {
                outcome: AnalysisOutcome::Complete(_),
                ..
            } | CompletedAnalysis::Configured {
                outcome: AnalysisOutcome::Complete(_),
                ..
            }
        );
        if let Some(document) = self.documents.get_mut(&uri) {
            document.failed_generation = failed.then_some(generation);
        }
        let (diagnostics, metadata) = match completion.output {
            CompletedAnalysis::Standalone {
                source,
                options,
                outcome,
            } => match outcome {
                AnalysisOutcome::Complete(analysis) => {
                    let acceptance = if analysis.diagnostics.is_empty() {
                        Acceptance::Checked
                    } else {
                        Acceptance::Rejected
                    };
                    let diagnostics = checker_to_lsp(&analysis.diagnostics, &source);
                    if let Some(document) = self.documents.get_mut(&uri) {
                        document.cached = None;
                    }
                    let retained_bytes = source
                        .capacity()
                        .saturating_add(analysis.retained_heap_bytes());
                    if retained_bytes <= self.remaining_cache_bytes()
                        && self.cached_analysis_count() < self.max_cached_analyses
                    {
                        if let Some(document) = self.documents.get_mut(&uri) {
                            if document.generation == generation {
                                document.cached = Some(CachedStandaloneAnalysis {
                                    generation,
                                    options,
                                    analysis,
                                });
                            }
                        }
                    }
                    (
                        diagnostics,
                        json!({
                            "scope": "document",
                            "acceptance": acceptance.as_str(),
                            "pythonVersion": options.python_version.as_str(),
                            "assumptions": [],
                        }),
                    )
                }
                AnalysisOutcome::Cancelled => self.control_failure(
                    "document",
                    "analysisCancelled",
                    "analysis was cancelled before completion".to_string(),
                ),
                AnalysisOutcome::Limited(limit) => self.control_failure(
                    "document",
                    "analysisLimited",
                    format!("analysis resource limit exceeded: {limit}"),
                ),
                AnalysisOutcome::Failed(failure) => self.control_failure(
                    "document",
                    "analysisFailed",
                    format!("analysis failed before completion: {failure}"),
                ),
            },
            CompletedAnalysis::Configured {
                snapshot,
                path,
                outcome,
            } => match outcome {
                AnalysisOutcome::Complete(analysis) => {
                    let source = snapshot.source_for_path(&path).unwrap_or_default();
                    let diagnostics = analysis
                        .files
                        .iter()
                        .find(|file| file.path == path)
                        .map(|file| {
                            checker_to_lsp_with_sources(
                                &file.diagnostics,
                                source,
                                &|related_path| {
                                    snapshot.source_for_path(related_path).map(str::to_string)
                                },
                            )
                        })
                        .unwrap_or_default();
                    let assumptions: Vec<_> = analysis
                        .assumptions()
                        .map(|assumption| {
                            json!({
                                "module": assumption.module.as_str(),
                                "interfacePath": assumption.interface_path,
                                "reason": assumption.reason.as_str(),
                            })
                        })
                        .collect();
                    let metadata = json!({
                        "scope": "project",
                        "acceptance": analysis.acceptance().as_str(),
                        "pythonVersion": analysis.python_version.as_str(),
                        "assumptions": assumptions,
                    });
                    let retained_bytes = std::mem::size_of::<CachedConfiguredProject>()
                        .saturating_add(snapshot.retained_heap_bytes())
                        .saturating_add(analysis.retained_heap_bytes());
                    self.configured_cache.remove(&uri);
                    self.prune_configured_projects();
                    let project = self
                        .configured_projects
                        .iter()
                        .find(|cached| cached.snapshot == snapshot)
                        .cloned()
                        .or_else(|| {
                            if retained_bytes > self.remaining_cache_bytes()
                                || self.cached_analysis_count() >= self.max_cached_analyses
                            {
                                return None;
                            }
                            let project = Arc::new(CachedConfiguredProject { snapshot, analysis });
                            self.configured_projects.push(project.clone());
                            Some(project)
                        });
                    if let Some(project) = project {
                        self.configured_cache.insert(
                            uri.clone(),
                            CachedConfiguredAnalysis {
                                generation,
                                path,
                                project,
                            },
                        );
                    }
                    (diagnostics, metadata)
                }
                AnalysisOutcome::Cancelled => {
                    self.project_failure("analysis was cancelled before completion".to_string())
                }
                AnalysisOutcome::Limited(limit) => {
                    self.project_failure(format!("analysis resource limit exceeded: {limit}"))
                }
                AnalysisOutcome::Failed(failure) => {
                    self.project_failure(format!("analysis failed before completion: {failure}"))
                }
            },
            CompletedAnalysis::ProjectFailure(message) => self.project_failure(message),
        };
        let version = self
            .documents
            .get(&uri)
            .and_then(|document| document.version);
        vec![Message::Notification(Notification {
            method: "textDocument/publishDiagnostics".into(),
            params: json!({
                "uri": uri,
                "version": version,
                "diagnostics": diagnostics,
                "applepieAnalysis": metadata,
            }),
        })]
    }

    fn freeze_analysis_input(
        &self,
        uri: &str,
        cancellation: &CancellationToken,
    ) -> AnalysisJobInput {
        let Some(document) = self.documents.get(uri) else {
            return AnalysisJobInput::ProjectFailure("document is not open".to_string());
        };
        let Some(path) = file_uri_path(uri) else {
            return AnalysisJobInput::Standalone {
                source: document.text.clone(),
                options: self.default_options,
            };
        };
        let Some(manifest) = discover_project_manifest(&path) else {
            return AnalysisJobInput::Standalone {
                source: document.text.clone(),
                options: self.default_options,
            };
        };
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                return AnalysisJobInput::ProjectFailure(format!(
                    "cannot access document {}: {error}",
                    path.display()
                ))
            }
        };
        let config = match load_project_config(manifest) {
            Ok(config) => config,
            Err(error) => return AnalysisJobInput::ProjectFailure(error.to_string()),
        };
        if !path.starts_with(&config.source_root) {
            return AnalysisJobInput::ProjectFailure(format!(
                "document {} is outside configured root project {}",
                path.display(),
                config.source_root.display(),
            ));
        }
        let mut sources = BTreeMap::new();
        for (open_uri, document) in &self.documents {
            let Some(open_path) = file_uri_path(open_uri) else {
                continue;
            };
            let Ok(open_path) = open_path.canonicalize() else {
                continue;
            };
            sources.insert(open_path, document.text.clone());
        }
        match capture_configured_project(&config, None, &sources, None, &self.limits, cancellation)
        {
            AnalysisOutcome::Complete(snapshot) => AnalysisJobInput::Configured { snapshot, path },
            AnalysisOutcome::Cancelled => AnalysisJobInput::ProjectFailure(
                "analysis was cancelled before completion".to_string(),
            ),
            AnalysisOutcome::Limited(limit) => AnalysisJobInput::ProjectFailure(format!(
                "analysis resource limit exceeded: {limit}"
            )),
            AnalysisOutcome::Failed(failure) => AnalysisJobInput::ProjectFailure(format!(
                "analysis failed before completion: {failure}"
            )),
        }
    }

    /// Run the server loop over a framed reader/writer until EOF or `exit`.
    /// Transport and decoding errors are returned to the host. Logging and
    /// process exit codes belong to the executable, not the library.
    pub fn run<R: BufRead, W: Write>(&mut self, reader: &mut R, writer: &mut W) -> io::Result<()> {
        loop {
            let Some(body) = read_message(reader)? else {
                return Ok(());
            };
            let message = serde_json::from_str(&body)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let result = self.handle_message(message);
            for outgoing in result.outgoing {
                write_message(writer, &outgoing)?;
            }
            if result.should_exit {
                return Ok(());
            }
        }
    }

    /// Advance the portable server state without running semantic work.
    /// Hosts should send `Send` messages, execute `Analyse` jobs on their
    /// worker, remove queued work on `Cancel`, and stop on `Stop`.
    pub fn receive(&mut self, message: Message) -> Vec<ServerAction> {
        match message {
            Message::Request(request) if request.method == "textDocument/hover" => {
                self.receive_hover(request)
            }
            Message::Request(request) => {
                let profile_change = request.method == "initialize"
                    && parse_initialization_options(&request.params)
                        .is_ok_and(|options| options != self.default_options);
                let mut actions = if profile_change {
                    self.invalidation_actions()
                } else {
                    Vec::new()
                };
                actions.push(ServerAction::Send(Message::Response(
                    self.handle_request(request),
                )));
                if profile_change {
                    actions.extend(self.schedule_all_open());
                }
                actions
            }
            Message::Notification(notification) => self.receive_notification(notification),
            Message::Response(_) => Vec::new(),
        }
    }

    /// Cancel all registered work and stop a host session. This is also used
    /// by stream adapters when input closes without an explicit `exit`.
    pub fn stop(&mut self) -> Vec<ServerAction> {
        let mut actions = self.invalidation_actions();
        self.invalidate_all_analysis();
        actions.push(ServerAction::Stop);
        actions
    }

    /// Conservatively invalidate every open document after a host-observed
    /// manifest, source, interface, or dependency filesystem change.
    pub fn filesystem_changed(&mut self) -> Vec<ServerAction> {
        let mut actions = self.invalidation_actions();
        self.invalidate_all_analysis();
        actions.extend(self.schedule_all_open());
        actions
    }

    /// Handle one decoded LSP message. An embedded host can call this from
    /// its own event loop without stdin, stdout, pipes, or a child process.
    /// This compatibility adapter executes every [`ServerAction::Analyse`]
    /// immediately on the calling thread; asynchronous hosts use [`Self::receive`]
    /// and [`Self::complete`] directly.
    pub fn handle_message(&mut self, message: Message) -> MessageResult {
        let mut queue = VecDeque::from(self.receive(message));
        let mut outgoing = Vec::new();
        let mut should_exit = false;
        while let Some(action) = queue.pop_front() {
            match action {
                ServerAction::Send(message) => outgoing.push(message),
                ServerAction::Analyse(job) => queue.extend(self.complete(job.execute())),
                ServerAction::Cancel(_) => {}
                ServerAction::Stop => should_exit = true,
            }
        }
        MessageResult {
            outgoing,
            should_exit,
        }
    }

    fn receive_hover(&mut self, request: Request) -> Vec<ServerAction> {
        let Some(uri) = request.params["textDocument"]["uri"].as_str() else {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            }))];
        };
        let Some(line) = request.params["position"]["line"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
        else {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            }))];
        };
        let Some(character) = request.params["position"]["character"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
        else {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            }))];
        };
        let uri = uri.to_string();
        let Some(generation) = self.documents.get(&uri).map(|document| document.generation) else {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            }))];
        };
        if let Some(result) = self.hover_from_cache(&uri, line, character) {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(result),
                error: None,
            }))];
        }
        if self.documents[&uri].failed_generation == Some(generation) {
            return vec![ServerAction::Send(Message::Response(Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            }))];
        }
        self.pending_hovers.push(PendingHover {
            id: request.id,
            uri: uri.clone(),
            generation,
            line,
            character,
        });
        if self.pending_by_uri.contains_key(&uri) {
            Vec::new()
        } else {
            self.begin_analysis(&uri)
                .map(ServerAction::Analyse)
                .into_iter()
                .collect()
        }
    }

    fn receive_notification(&mut self, notification: Notification) -> Vec<ServerAction> {
        match notification.method.as_str() {
            "initialized" => Vec::new(),
            "textDocument/didOpen" => {
                let Some(uri) = notification.params["textDocument"]["uri"].as_str() else {
                    return Vec::new();
                };
                let Some(text) = notification.params["textDocument"]["text"].as_str() else {
                    return Vec::new();
                };
                let uri = uri.to_string();
                let text = text.to_string();
                let version = notification.params["textDocument"]["version"].as_i64();
                let mut actions = self.invalidation_actions();
                self.replace_document(uri, text, version);
                actions.extend(self.schedule_all_open());
                actions
            }
            "textDocument/didChange" => {
                let Some(uri) = notification.params["textDocument"]["uri"].as_str() else {
                    return Vec::new();
                };
                let Some(text) = notification.params["contentChanges"]
                    .as_array()
                    .and_then(|changes| changes.last())
                    .and_then(|change| change["text"].as_str())
                else {
                    return Vec::new();
                };
                let version = notification.params["textDocument"]["version"].as_i64();
                let Some(current) = self.documents.get(uri) else {
                    return Vec::new();
                };
                if let (Some(current), Some(incoming)) = (current.version, version) {
                    if incoming <= current {
                        return Vec::new();
                    }
                }
                let uri = uri.to_string();
                let text = text.to_string();
                let mut actions = self.invalidation_actions();
                self.replace_document(uri, text, version);
                actions.extend(self.schedule_all_open());
                actions
            }
            "textDocument/didSave" => {
                let Some(uri) = notification.params["textDocument"]["uri"].as_str() else {
                    return Vec::new();
                };
                if !self.documents.contains_key(uri) {
                    return Vec::new();
                }
                // A save can coincide with manifest or dependency changes on
                // disk. Conservatively recapture every open project snapshot.
                let mut actions = self.invalidation_actions();
                self.invalidate_all_analysis();
                actions.extend(self.schedule_all_open());
                actions
            }
            "textDocument/didClose" => {
                let Some(uri) = notification.params["textDocument"]["uri"].as_str() else {
                    return Vec::new();
                };
                let uri = uri.to_string();
                let mut actions = self.invalidation_actions();
                self.invalidate_all_analysis();
                self.documents.remove(&uri);
                actions.push(ServerAction::Send(Message::Notification(Notification {
                    method: "textDocument/publishDiagnostics".into(),
                    params: json!({ "uri": uri, "diagnostics": [] }),
                })));
                actions.extend(self.schedule_all_open());
                actions
            }
            "$/cancelRequest" => self.cancel_request(&notification.params),
            "workspace/didChangeWatchedFiles" => {
                if notification.params["changes"]
                    .as_array()
                    .is_some_and(|changes| !changes.is_empty())
                {
                    self.filesystem_changed()
                } else {
                    Vec::new()
                }
            }
            "exit" => self.stop(),
            _ => Vec::new(),
        }
    }

    fn handle_request(&mut self, request: Request) -> Response {
        match request.method.as_str() {
            "initialize" => match parse_initialization_options(&request.params) {
                Ok(options) => {
                    if self.default_options != options {
                        self.invalidate_all_analysis();
                    }
                    self.default_options = options;
                    Response {
                        id: request.id,
                        result: Some(json!({
                            "capabilities": {
                                "textDocumentSync": {
                                    "openClose": true,
                                    "change": 1,
                                },
                                "hoverProvider": true,
                            },
                            "serverInfo": {
                                "name": SERVER_NAME,
                                "version": env!("CARGO_PKG_VERSION"),
                            },
                        })),
                        error: None,
                    }
                }
                Err(message) => Response {
                    id: request.id,
                    result: None,
                    error: Some(ResponseError {
                        code: INVALID_PARAMS,
                        message,
                        data: None,
                    }),
                },
            },
            "shutdown" => Response {
                id: request.id,
                result: Some(Value::Null),
                error: None,
            },
            _ => Response {
                id: request.id,
                result: None,
                error: Some(ResponseError {
                    code: METHOD_NOT_FOUND,
                    message: format!("method not found: {}", request.method),
                    data: None,
                }),
            },
        }
    }

    fn control_failure(&self, scope: &str, code: &str, message: String) -> (Vec<Value>, Value) {
        let diagnostic = json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 0 },
            },
            "severity": 1,
            "code": code,
            "source": "applepie",
            "message": message,
        });
        (
            vec![diagnostic],
            json!({
                "scope": scope,
                "acceptance": null,
                "pythonVersion": self.default_options.python_version.as_str(),
                "assumptions": [],
                "error": message,
            }),
        )
    }

    fn project_failure(&self, message: String) -> (Vec<Value>, Value) {
        let diagnostic = json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 0 },
            },
            "severity": 1,
            "code": "projectAnalysisFailed",
            "source": "applepie",
            "message": format!("project analysis failed: {message}"),
        });
        (
            vec![diagnostic],
            json!({
                "scope": "project",
                "acceptance": null,
                "assumptions": [],
                "error": message,
            }),
        )
    }

    fn schedule_all_open(&mut self) -> Vec<ServerAction> {
        let mut uris = self.documents.keys().cloned().collect::<Vec<_>>();
        uris.sort();
        uris.into_iter()
            .filter_map(|uri| self.begin_analysis(&uri))
            .map(ServerAction::Analyse)
            .collect()
    }

    fn invalidation_actions(&mut self) -> Vec<ServerAction> {
        let mut ids = self.pending.keys().copied().collect::<Vec<_>>();
        ids.sort_by_key(|id| id.get());
        let mut actions = ids
            .into_iter()
            .map(ServerAction::Cancel)
            .collect::<Vec<_>>();
        actions.extend(
            self.pending_hovers
                .drain(..)
                .map(|hover| ServerAction::Send(Message::Response(cancelled_response(hover.id)))),
        );
        actions
    }

    fn cancel_request(&mut self, params: &Value) -> Vec<ServerAction> {
        let Ok(id) = serde_json::from_value::<crate::jsonrpc::Id>(params["id"].clone()) else {
            return Vec::new();
        };
        let mut cancelled = Vec::new();
        self.pending_hovers.retain(|hover| {
            if hover.id == id {
                cancelled.push(hover.id.clone());
                false
            } else {
                true
            }
        });
        cancelled
            .into_iter()
            .map(|id| ServerAction::Send(Message::Response(cancelled_response(id))))
            .collect()
    }

    fn hover_from_cache(&self, uri: &str, line: u32, character: u32) -> Option<Value> {
        let document = self.documents.get(uri)?;
        if let Some(cached) = self.configured_cache.get(uri) {
            if cached.generation == document.generation {
                let source = cached.project.snapshot.source_for_path(&cached.path)?;
                let types = &cached
                    .project
                    .analysis
                    .files
                    .iter()
                    .find(|file| file.path == cached.path)?
                    .types;
                return Some(render_hover(source, types, line, character).unwrap_or(Value::Null));
            }
        }
        let cached = document.cached.as_ref()?;
        if cached.generation != document.generation || cached.options != self.default_options {
            return None;
        }
        Some(
            render_hover(&document.text, &cached.analysis.types, line, character)
                .unwrap_or(Value::Null),
        )
    }

    fn replace_document(&mut self, uri: String, text: String, version: Option<i64>) {
        // Any open buffer can be a dependency of any configured document.
        // Until project-scoped invalidation is available, invalidate every
        // cached/pending result so a dependency edit cannot publish stale work.
        self.invalidate_all_analysis();
        self.next_generation = self.next_generation.saturating_add(1);
        self.documents.insert(
            uri,
            DocumentRecord {
                text,
                version,
                generation: self.next_generation,
                cached: None,
                failed_generation: None,
            },
        );
    }

    fn cancel_pending_uri(&mut self, uri: &str) {
        if let Some(id) = self.pending_by_uri.remove(uri) {
            if let Some(pending) = self.pending.remove(&id) {
                pending.cancellation.cancel();
            }
        }
    }

    fn invalidate_all_analysis(&mut self) {
        for pending in self.pending.values() {
            pending.cancellation.cancel();
        }
        self.pending.clear();
        self.pending_by_uri.clear();
        for document in self.documents.values_mut() {
            self.next_generation = self.next_generation.saturating_add(1);
            document.generation = self.next_generation;
            document.cached = None;
            document.failed_generation = None;
        }
        self.configured_cache.clear();
        self.configured_projects.clear();
    }

    fn remaining_cache_bytes(&self) -> usize {
        self.max_cached_bytes
            .saturating_sub(self.cached_retained_bytes())
    }

    fn cached_retained_bytes(&self) -> usize {
        let standalone = self
            .documents
            .values()
            .filter_map(|document| {
                document.cached.as_ref().map(|cached| {
                    document
                        .text
                        .capacity()
                        .saturating_add(cached.analysis.retained_heap_bytes())
                })
            })
            .sum::<usize>();
        self.configured_projects
            .iter()
            .fold(standalone, |total, cached| {
                total.saturating_add(
                    std::mem::size_of::<CachedConfiguredProject>()
                        .saturating_add(cached.snapshot.retained_heap_bytes())
                        .saturating_add(cached.analysis.retained_heap_bytes()),
                )
            })
    }

    fn cached_analysis_count(&self) -> usize {
        self.documents
            .values()
            .filter(|document| document.cached.is_some())
            .count()
            .saturating_add(self.configured_projects.len())
    }

    fn prune_configured_projects(&mut self) {
        self.configured_projects
            .retain(|project| Arc::strong_count(project) > 1);
    }
}

fn render_hover(
    source: &str,
    types: &applepie_checker::TypeMap,
    line: u32,
    character: u32,
) -> Option<Value> {
    let offset = position_to_offset(source, line, character);
    let (range, ty) = types.type_range_at(offset)?;
    let (start_line, start_character) = position_at(source, range.start);
    let (end_line, end_character) = position_at(source, range.end);
    Some(json!({
        "contents": {
            "kind": "markdown",
            "value": format!("```python\n{}\n```", ty.display()),
        },
        "range": {
            "start": { "line": start_line, "character": start_character },
            "end": { "line": end_line, "character": end_character },
        },
    }))
}

fn cancelled_response(id: crate::jsonrpc::Id) -> Response {
    Response {
        id,
        result: None,
        error: Some(ResponseError {
            code: REQUEST_CANCELLED,
            message: "request cancelled".to_string(),
            data: None,
        }),
    }
}

fn parse_initialization_options(params: &Value) -> Result<AnalysisOptions, String> {
    let Some(value) = params.get("initializationOptions") else {
        return Ok(AnalysisOptions::default());
    };
    if value.is_null() {
        return Ok(AnalysisOptions::default());
    }
    let object = value
        .as_object()
        .ok_or("initializationOptions must be an object")?;
    for key in object.keys() {
        if key != "pythonVersion" && key != "requireImplementations" {
            return Err(format!("unknown ApplePie initialization option '{key}'"));
        }
    }
    let version = match object.get("pythonVersion") {
        Some(value) => PythonVersion::try_from(
            value
                .as_str()
                .ok_or("pythonVersion must be '3.15'")?
                .to_string(),
        )?,
        None => PythonVersion::default(),
    };
    let require = match object.get("requireImplementations") {
        Some(value) => value
            .as_bool()
            .ok_or("requireImplementations must be a boolean")?,
        None => false,
    };
    Ok(AnalysisOptions {
        python_version: version,
        interface_policy: if require {
            InterfacePolicy::RequireImplementations
        } else {
            InterfacePolicy::ReportAssumptions
        },
    })
}

fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let encoded = encoded.strip_prefix("localhost").unwrap_or(encoded);
    if !encoded.starts_with('/') {
        return None;
    }
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_digit(high)? << 4) | hex_digit(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok().map(PathBuf::from)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonrpc::read_message;
    use std::io::Cursor;

    fn session(input: &str) -> Vec<String> {
        let mut server = Server::new();
        let mut reader = Cursor::new(input.as_bytes().to_vec());
        let mut output = Vec::new();
        server.run(&mut reader, &mut output).unwrap();
        let mut messages = Vec::new();
        let mut cursor = Cursor::new(output);
        while let Some(body) = read_message(&mut cursor).unwrap() {
            messages.push(body);
        }
        messages
    }

    fn framed(message: &Value) -> String {
        let body = serde_json::to_string(message).unwrap();
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    #[test]
    fn unknown_method_gets_method_not_found() {
        let input = format!(
            "{}{}",
            framed(
                &json!({"jsonrpc": "2.0", "id": 9, "method": "textDocument/definition", "params": {}})
            ),
            framed(&json!({"jsonrpc": "2.0", "method": "exit"})),
        );
        let out = session(&input);
        let v: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(v["id"], 9);
        assert_eq!(v["error"]["code"], -32601);
    }

    #[test]
    fn did_open_publishes_checker_diagnostics() {
        let source = "def f(x: int) -> int:\n    return \"a\"\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": "file:///demo.py",
                        "languageId": "python",
                        "version": 1,
                        "text": source,
                    }
                }
            })),
            framed(&json!({"jsonrpc": "2.0", "method": "exit"})),
        );
        let out = session(&input);
        assert_eq!(out.len(), 2);
        let v: Value = serde_json::from_str(&out[1]).unwrap();
        assert_eq!(v["method"], "textDocument/publishDiagnostics");
        assert_eq!(v["params"]["uri"], "file:///demo.py");
        let diags = v["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0]["code"], "AP2020");
        // The offending `return` is on line 2 (0-based line 1).
        assert_eq!(diags[0]["range"]["start"]["line"], 1);
    }

    #[test]
    fn source_limit_is_not_published_as_a_completed_rejection() {
        let mut server = Server::new();
        server.limits = AnalysisLimits {
            max_source_bytes: 4,
            ..AnalysisLimits::default()
        };
        let result = server.handle_message(Message::Notification(Notification {
            method: "textDocument/didOpen".to_string(),
            params: json!({
                "textDocument": {
                    "uri": "file:///limited.py",
                    "text": "value: int = 1\n",
                }
            }),
        }));
        let [Message::Notification(notification)] = result.outgoing.as_slice() else {
            panic!("didOpen did not publish diagnostics")
        };
        assert_eq!(
            notification.params["applepieAnalysis"]["acceptance"],
            Value::Null
        );
        assert_eq!(
            notification.params["diagnostics"][0]["code"],
            "analysisLimited"
        );
    }

    #[test]
    fn configured_source_limit_is_a_project_failure_not_standalone_success() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("applepie-lsp-limit-{nonce}"));
        let package = root.join("src/orchard");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("__init__.py"), "").unwrap();
        let entry = package.join("main.py");
        fs::write(&entry, "value: int = 1\n").unwrap();
        fs::write(
            root.join("applepie.toml"),
            "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
        )
        .unwrap();

        let mut server = Server::new();
        server.limits = AnalysisLimits {
            max_source_bytes: 8,
            ..AnalysisLimits::default()
        };
        let result = server.handle_message(Message::Notification(Notification {
            method: "textDocument/didOpen".to_string(),
            params: json!({
                "textDocument": {
                    "uri": format!("file://{}", entry.display()),
                    "text": "value: int = 1\n",
                }
            }),
        }));
        let [Message::Notification(notification)] = result.outgoing.as_slice() else {
            panic!("configured didOpen did not publish diagnostics")
        };
        assert_eq!(
            notification.params["applepieAnalysis"]["acceptance"],
            Value::Null
        );
        assert_eq!(
            notification.params["diagnostics"][0]["code"],
            "projectAnalysisFailed"
        );
        assert!(notification.params["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("source bytes limit exceeded"));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn did_change_rechecks_and_did_close_clears() {
        let good = "def f(x: int) -> int:\n    return x\n";
        let bad = "x: int = \"s\"\n";
        let input = format!(
            "{}{}{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": good}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": "file:///a.py"},
                    "contentChanges": [{"text": bad}],
                }
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didClose",
                "params": {"textDocument": {"uri": "file:///a.py"}}
            })),
            framed(&json!({"jsonrpc": "2.0", "method": "exit"})),
        );
        let out = session(&input);
        assert_eq!(out.len(), 4);
        // didOpen: clean file → no diagnostics.
        let v1: Value = serde_json::from_str(&out[1]).unwrap();
        assert_eq!(v1["params"]["diagnostics"].as_array().unwrap().len(), 0);
        // didChange: bad file → one AP2010 diagnostic.
        let v2: Value = serde_json::from_str(&out[2]).unwrap();
        let diags = v2["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0]["code"], "AP2010");
        // didClose: empty diagnostics.
        let v3: Value = serde_json::from_str(&out[3]).unwrap();
        assert_eq!(v3["params"]["diagnostics"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn standalone_cache_tracks_versions_generations_and_policy_changes() {
        let uri = "file:///cache.py";
        let mut server = Server::new();
        let open = |version, text: &str| {
            Message::Notification(Notification {
                method: "textDocument/didOpen".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": version, "text": text}
                }),
            })
        };
        let change = |version, text: &str| {
            Message::Notification(Notification {
                method: "textDocument/didChange".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": version},
                    "contentChanges": [{"text": text}],
                }),
            })
        };
        let hover = |id| {
            Message::Request(Request {
                id: crate::jsonrpc::Id::Number(id),
                method: "textDocument/hover".to_string(),
                params: json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": 0, "character": 0},
                }),
            })
        };

        server.handle_message(open(1, "value: int = 1\n"));
        assert_eq!(server.analysis_runs, 1);
        server.handle_message(hover(1));
        server.handle_message(hover(2));
        assert_eq!(
            server.analysis_runs, 1,
            "unchanged hover must reuse analysis"
        );

        server.handle_message(change(2, "value: int = 2\n"));
        assert_eq!(server.analysis_runs, 2);
        let stale = server.handle_message(change(2, "value: str = \"stale\"\n"));
        assert!(stale.outgoing.is_empty());
        assert_eq!(server.analysis_runs, 2);
        assert_eq!(server.documents[uri].text, "value: int = 2\n");

        server.handle_message(Message::Request(Request {
            id: crate::jsonrpc::Id::Number(3),
            method: "initialize".to_string(),
            params: json!({"initializationOptions": {"requireImplementations": true}}),
        }));
        server.handle_message(hover(4));
        assert_eq!(
            server.analysis_runs, 3,
            "policy change must invalidate cache"
        );

        server.handle_message(Message::Notification(Notification {
            method: "textDocument/didClose".to_string(),
            params: json!({"textDocument": {"uri": uri}}),
        }));
        server.handle_message(open(1, "value: int = 3\n"));
        assert_eq!(
            server.analysis_runs, 4,
            "reopen must use a fresh generation"
        );
    }

    #[test]
    fn completed_analysis_caches_obey_the_session_retained_byte_budget() {
        let mut server = Server::new();
        let open = |uri: &str, text: &str| {
            Message::Notification(Notification {
                method: "textDocument/didOpen".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": 1, "text": text}
                }),
            })
        };
        let hover = |uri: &str, id| {
            Message::Request(Request {
                id: crate::jsonrpc::Id::Number(id),
                method: "textDocument/hover".to_string(),
                params: json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": 0, "character": 0},
                }),
            })
        };

        server.handle_message(open("file:///a.py", "a: int = 1\n"));
        let first_bytes = server.cached_retained_bytes();
        assert!(first_bytes > "a: int = 1\n".len());
        server.max_cached_bytes = first_bytes;
        server.handle_message(open("file:///b.py", "b: int = 2\n"));
        assert!(server.cached_retained_bytes() <= server.max_cached_bytes);
        assert!(server.documents["file:///a.py"].cached.is_some());
        assert!(server.documents["file:///b.py"].cached.is_none());

        let runs = server.analysis_runs;
        server.handle_message(hover("file:///a.py", 1));
        assert_eq!(server.analysis_runs, runs, "retained entry must be reused");
        server.handle_message(hover("file:///b.py", 2));
        assert_eq!(
            server.analysis_runs,
            runs + 1,
            "entry beyond the byte budget must be recomputed"
        );
        assert!(server.cached_retained_bytes() <= server.max_cached_bytes);
    }

    #[test]
    fn zero_length_sources_cannot_bypass_the_cache_entry_cap() {
        let mut server = Server::new();
        server.max_cached_bytes = usize::MAX;
        server.max_cached_analyses = 1;
        let open = |uri: &str| {
            Message::Notification(Notification {
                method: "textDocument/didOpen".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": 1, "text": ""}
                }),
            })
        };

        server.handle_message(open("untitled:first"));
        server.handle_message(open("untitled:second"));
        assert_eq!(server.cached_analysis_count(), 1);
        assert!(server.documents["untitled:first"].cached.is_some());
        assert!(server.documents["untitled:second"].cached.is_none());
    }

    #[test]
    fn owned_jobs_are_send_and_reject_stale_completions() {
        fn assert_send<T: Send>() {}
        assert_send::<AnalysisJob>();
        assert_send::<AnalysisCompletion>();

        let uri = "file:///async.py";
        let mut server = Server::new();
        server.replace_document(uri.into(), "value: int = \"old\"\n".into(), Some(1));
        let old = server.begin_analysis(uri).unwrap();
        let old_token = old.cancellation_token();

        server.replace_document(uri.into(), "value: int = 1\n".into(), Some(2));
        assert!(old_token.is_cancelled());
        let current = server.begin_analysis(uri).unwrap();
        let publication = server.complete(current.execute());
        let [ServerAction::Send(Message::Notification(publication))] = publication.as_slice()
        else {
            panic!("current completion did not publish diagnostics")
        };
        assert_eq!(publication.params["version"], 2);
        assert_eq!(publication.params["diagnostics"], json!([]));
        assert!(server.complete(old.execute()).is_empty());

        let before_close = server.begin_analysis(uri).unwrap();
        let before_close_token = before_close.cancellation_token();
        server.receive(Message::Notification(Notification {
            method: "textDocument/didClose".into(),
            params: json!({"textDocument": {"uri": uri}}),
        }));
        assert!(before_close_token.is_cancelled());
        server.replace_document(uri.into(), "value: int = 2\n".into(), Some(1));
        assert!(server.complete(before_close.execute()).is_empty());

        let before_dependency_edit = server.begin_analysis(uri).unwrap();
        let dependency_token = before_dependency_edit.cancellation_token();
        server.replace_document(
            "file:///dependency.py".into(),
            "answer: int = 42\n".into(),
            Some(1),
        );
        assert!(dependency_token.is_cancelled());
        assert!(server.complete(before_dependency_edit.execute()).is_empty());

        let before_policy_change = server.begin_analysis(uri).unwrap();
        let policy_token = before_policy_change.cancellation_token();
        server.handle_request(Request {
            id: crate::jsonrpc::Id::Number(1),
            method: "initialize".into(),
            params: json!({"initializationOptions": {"requireImplementations": true}}),
        });
        assert!(policy_token.is_cancelled());
        assert!(server.complete(before_policy_change.execute()).is_empty());
    }

    #[test]
    fn configured_job_executes_from_its_frozen_snapshot() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("applepie-lsp-job-{nonce}"));
        let package = root.join("src/app");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            root.join("applepie.toml"),
            "[project]\nname = \"app\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        fs::write(package.join("__init__.py"), "").unwrap();
        let entry = package.join("main.py");
        let source = "value: int = \"wrong\"\n";
        fs::write(&entry, source).unwrap();
        let uri = format!("file://{}", entry.display());

        let mut server = Server::new();
        server.replace_document(uri.clone(), source.into(), Some(7));
        let job = server.begin_analysis(&uri).unwrap();
        fs::remove_dir_all(&root).unwrap();

        let publication = server.complete(job.execute());
        let [ServerAction::Send(Message::Notification(publication))] = publication.as_slice()
        else {
            panic!("frozen configured completion did not publish diagnostics")
        };
        assert_eq!(publication.params["version"], 7);
        assert_eq!(publication.params["applepieAnalysis"]["scope"], "project");
        assert_eq!(publication.params["diagnostics"][0]["code"], "AP2010");
        assert!(server.configured_cache.contains_key(&uri));
    }

    #[test]
    fn configured_documents_share_one_exact_project_cache_entry() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("applepie-lsp-shared-cache-{nonce}"));
        let package = root.join("src/app");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            root.join("applepie.toml"),
            "[project]\nname = \"app\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        fs::write(package.join("__init__.py"), "").unwrap();
        let first = package.join("first.py");
        let second = package.join("second.py");
        let first_source = "first: int = 1\n";
        let second_source = "second: str = \"two\"\nsecond\n";
        fs::write(&first, first_source).unwrap();
        fs::write(&second, second_source).unwrap();
        let first_uri = format!("file://{}", first.display());
        let second_uri = format!("file://{}", second.display());

        let mut server = Server::new();
        server.replace_document(first_uri.clone(), first_source.into(), Some(1));
        server.replace_document(second_uri.clone(), second_source.into(), Some(1));
        let first_job = server.begin_analysis(&first_uri).unwrap();
        let second_job = server.begin_analysis(&second_uri).unwrap();
        server.complete(first_job.execute());
        server.complete(second_job.execute());

        let first_cache = &server.configured_cache[&first_uri];
        let second_cache = &server.configured_cache[&second_uri];
        assert!(Arc::ptr_eq(&first_cache.project, &second_cache.project));
        assert_eq!(server.configured_projects.len(), 1);
        assert_eq!(
            server.cached_retained_bytes(),
            std::mem::size_of::<CachedConfiguredProject>()
                + first_cache.project.snapshot.retained_heap_bytes()
                + first_cache.project.analysis.retained_heap_bytes()
        );
        let runs = server.analysis_runs;
        let hover = server.handle_message(Message::Request(Request {
            id: crate::jsonrpc::Id::Number(55),
            method: "textDocument/hover".into(),
            params: json!({
                "textDocument": {"uri": second_uri},
                "position": {"line": 1, "character": 1},
            }),
        }));
        let [Message::Response(response)] = hover.outgoing.as_slice() else {
            panic!("shared project cache did not answer hover")
        };
        assert_eq!(
            response.result.as_ref().unwrap()["contents"]["value"],
            "```python\nstr\n```"
        );
        assert_eq!(server.analysis_runs, runs);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn receive_waits_hover_for_the_exact_job_even_without_cache_admission() {
        let uri = "file:///scheduled.py";
        let mut server = Server::new();
        server.max_cached_bytes = 1;
        let mut opened = server.receive(Message::Notification(Notification {
            method: "textDocument/didOpen".into(),
            params: json!({
                "textDocument": {
                    "uri": uri,
                    "version": 1,
                    "text": "value: int = 1\nvalue\n",
                }
            }),
        }));
        let [ServerAction::Analyse(_)] = opened.as_slice() else {
            panic!("didOpen must hand semantic work to the host")
        };
        let ServerAction::Analyse(job) = opened.pop().unwrap() else {
            unreachable!()
        };

        let waiting = server.receive(Message::Request(Request {
            id: crate::jsonrpc::Id::Number(41),
            method: "textDocument/hover".into(),
            params: json!({
                "textDocument": {"uri": uri},
                "position": {"line": 1, "character": 1},
            }),
        }));
        assert!(waiting.is_empty(), "hover must wait for the current job");

        let completed = server.complete(job.execute());
        let [ServerAction::Send(Message::Notification(publication)), ServerAction::Send(Message::Response(hover))] =
            completed.as_slice()
        else {
            panic!("completion must publish and satisfy the waiting hover once")
        };
        assert_eq!(publication.params["version"], 1);
        assert_eq!(hover.id, crate::jsonrpc::Id::Number(41));
        assert_eq!(
            hover.result.as_ref().unwrap()["contents"]["value"],
            "```python\nint\n```"
        );
        assert!(server.documents[uri].cached.is_none());
    }

    #[test]
    fn receive_coalesces_edits_and_cancels_pending_hover_exactly_once() {
        let uri = "file:///coalesced.py";
        let mut server = Server::new();
        let mut opened = server.receive(Message::Notification(Notification {
            method: "textDocument/didOpen".into(),
            params: json!({
                "textDocument": {"uri": uri, "version": 1, "text": "value: int = 1\n"}
            }),
        }));
        let ServerAction::Analyse(old_job) = opened.pop().unwrap() else {
            panic!("didOpen did not schedule a job")
        };
        let old_id = old_job.id();
        let old_token = old_job.cancellation_token();

        assert!(server
            .receive(Message::Request(Request {
                id: crate::jsonrpc::Id::String("hover-1".into()),
                method: "textDocument/hover".into(),
                params: json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": 0, "character": 1},
                }),
            }))
            .is_empty());
        let cancelled = server.receive(Message::Notification(Notification {
            method: "$/cancelRequest".into(),
            params: json!({"id": "hover-1"}),
        }));
        let [ServerAction::Send(Message::Response(response))] = cancelled.as_slice() else {
            panic!("request cancellation did not resolve the pending hover")
        };
        assert_eq!(response.error.as_ref().unwrap().code, REQUEST_CANCELLED);

        let changed = server.receive(Message::Notification(Notification {
            method: "textDocument/didChange".into(),
            params: json!({
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": "value: str = \"new\"\n"}],
            }),
        }));
        let [ServerAction::Cancel(cancelled_id), ServerAction::Analyse(_)] = changed.as_slice()
        else {
            panic!("new revision must cancel old work and schedule one replacement")
        };
        assert_eq!(*cancelled_id, old_id);
        assert!(old_token.is_cancelled());
        let mut changed = changed;
        let ServerAction::Analyse(new_job) = changed.pop().unwrap() else {
            unreachable!()
        };

        assert!(server.complete(old_job.execute()).is_empty());
        let completed = server.complete(new_job.execute());
        let [ServerAction::Send(Message::Notification(publication))] = completed.as_slice() else {
            panic!("replacement job did not publish exactly once")
        };
        assert_eq!(publication.params["version"], 2);
        assert_eq!(publication.params["diagnostics"], json!([]));
    }

    #[test]
    fn watched_file_changes_cancel_and_recapture_open_projects() {
        let uri = "file:///watched.py";
        let mut server = Server::new();
        let mut opened = server.receive(Message::Notification(Notification {
            method: "textDocument/didOpen".into(),
            params: json!({
                "textDocument": {"uri": uri, "version": 1, "text": "value: int = 1\n"}
            }),
        }));
        let ServerAction::Analyse(old) = opened.pop().unwrap() else {
            panic!("didOpen did not schedule a job")
        };
        let old_id = old.id();
        let token = old.cancellation_token();

        let changed = server.receive(Message::Notification(Notification {
            method: "workspace/didChangeWatchedFiles".into(),
            params: json!({
                "changes": [{"uri": "file:///applepie.toml", "type": 2}]
            }),
        }));
        let [ServerAction::Cancel(cancelled), ServerAction::Analyse(new)] = changed.as_slice()
        else {
            panic!("filesystem change did not replace the open-document job")
        };
        assert_eq!(*cancelled, old_id);
        assert!(token.is_cancelled());
        assert!(new.id().get() > old_id.get());
        assert!(server.complete(old.execute()).is_empty());
    }

    #[test]
    fn did_save_recaptures_and_reports_the_document() {
        let bad = "x: int = \"s\"\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": bad}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didSave",
                "params": {"textDocument": {"uri": "file:///a.py"}}
            })),
        );
        let out = session(&input);
        // didSave re-publishes the same diagnostics as didOpen.
        assert_eq!(out.len(), 3);
        let v1: Value = serde_json::from_str(&out[1]).unwrap();
        let v2: Value = serde_json::from_str(&out[2]).unwrap();
        assert_eq!(v1["params"]["diagnostics"], v2["params"]["diagnostics"]);
    }

    #[test]
    fn hover_reports_the_inferred_type_under_the_cursor() {
        let source = "def double(x: int) -> int:\n    return x * 2\n\nn: int = double(3)\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": source}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/hover",
                "params": {
                    "textDocument": {"uri": "file:///a.py"},
                    "position": {"line": 3, "character": 16}, // over the `3` arg of `double(3)`
                }
            })),
        );
        let out = session(&input);
        assert_eq!(out.len(), 3);
        let v: Value = serde_json::from_str(&out[2]).unwrap();
        assert_eq!(v["id"], 2);
        assert!(v["error"].is_null());
        assert_eq!(v["result"]["contents"]["value"], "```python\nint\n```");
    }

    #[test]
    fn hover_uses_place_facts_and_reflects_call_invalidation() {
        let source = concat!(
            "class Box:\n",
            "    value: int | None\n",
            "def may_mutate(box: Box) -> None:\n",
            "    return None\n",
            "box: Box = Box()\n",
            "if box.value != None:\n",
            "    before: int = box.value\n",
            "    may_mutate(box)\n",
            "    after: int | None = box.value\n",
        );
        let request = |id, line, character| {
            framed(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "textDocument/hover",
                "params": {
                    "textDocument": {"uri": "file:///a.py"},
                    "position": {"line": line, "character": character},
                }
            }))
        };
        let input = format!(
            "{}{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": source}}
            })),
            request(2, 6, 26),
            request(3, 8, 30),
        );
        let out = session(&input);
        assert_eq!(out.len(), 4);
        let before: Value = serde_json::from_str(&out[2]).unwrap();
        let after: Value = serde_json::from_str(&out[3]).unwrap();
        assert_eq!(before["result"]["contents"]["value"], "```python\nint\n```");
        assert_eq!(
            after["result"]["contents"]["value"],
            "```python\nint | None\n```"
        );
    }

    #[test]
    fn hover_over_a_callee_name_shows_the_callable() {
        let source = "def double(x: int) -> int:\n    return x * 2\n\nn: int = double(3)\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": source}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/hover",
                "params": {
                    "textDocument": {"uri": "file:///a.py"},
                    "position": {"line": 3, "character": 9}, // over `double` in `double(3)`
                }
            })),
        );
        let out = session(&input);
        let v: Value = serde_json::from_str(&out[2]).unwrap();
        let value = v["result"]["contents"]["value"].as_str().unwrap();
        assert!(
            value.starts_with("```python\ndef (x: int) -> int"),
            "got {value}"
        );
    }

    #[test]
    fn hover_over_a_definition_name_shows_the_callable() {
        let source = "def double(x: int) -> int:\n    return x * 2\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": source}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/hover",
                "params": {
                    "textDocument": {"uri": "file:///a.py"},
                    "position": {"line": 0, "character": 5}, // over `double`
                }
            })),
        );
        let out = session(&input);
        let v: Value = serde_json::from_str(&out[2]).unwrap();
        let value = v["result"]["contents"]["value"].as_str().unwrap();
        assert!(
            value.starts_with("```python\ndef (x: int) -> int"),
            "got {value}"
        );
        assert_eq!(v["result"]["range"]["start"]["character"], 0);
        assert_eq!(v["result"]["range"]["end"]["character"], 10);
    }

    #[test]
    fn hover_on_an_unopened_document_is_null() {
        let source = "x: int = 5\n";
        let input = format!(
            "{}{}{}",
            framed(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            framed(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": "file:///a.py", "text": source}}
            })),
            framed(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/hover",
                "params": {
                    "textDocument": {"uri": "file:///not_open.py"},
                    "position": {"line": 0, "character": 0}
                }
            })),
        );
        let out = session(&input);
        let v: Value = serde_json::from_str(&out[2]).unwrap();
        assert!(v["result"].is_null());
    }

    #[test]
    fn configured_documents_use_nearest_manifest_and_unsaved_text() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("applepie-lsp-manifest-{nonce}"));
        let geometry = base.join("geometry");
        let orchard = base.join("orchard");
        fs::create_dir_all(geometry.join("src/geometry")).unwrap();
        fs::create_dir_all(orchard.join("src/orchard")).unwrap();
        fs::write(geometry.join("src/geometry/__init__.py"), "").unwrap();
        fs::write(
            geometry.join("src/geometry/api.py"),
            "def answer() -> int:\n    return 42\n",
        )
        .unwrap();
        fs::write(
            geometry.join("applepie.toml"),
            "[project]\nname = \"geometry\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        fs::write(orchard.join("src/orchard/__init__.py"), "").unwrap();
        fs::write(
            orchard.join("applepie.toml"),
            concat!(
                "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
                "\n[dependencies]\ngeometry = { path = \"../geometry\" }\n",
            ),
        )
        .unwrap();
        let entry = orchard.join("src/orchard/main.py");
        let disk_source = "from geometry.api import answer\nvalue: int = answer()\n";
        fs::write(&entry, disk_source).unwrap();
        let uri = format!("file://{}", entry.display());
        let unsaved = "from geometry.api import answer\nvalue: str = answer()\n";
        let mut server = Server::new();
        server.max_cached_bytes = 1;
        server.replace_document(uri.clone(), unsaved.into(), Some(1));

        let job = server.begin_analysis(&uri).unwrap();
        let actions = server.complete(job.execute());
        let [ServerAction::Send(Message::Notification(message))] = actions.as_slice() else {
            panic!("publish must be a notification");
        };
        let diagnostics = message.params["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["code"], "AP2010");
        assert!(server.configured_cache.is_empty());
        let runs = server.analysis_runs;
        let job = server.begin_analysis(&uri).unwrap();
        server.complete(job.execute());
        assert_eq!(
            server.analysis_runs,
            runs + 1,
            "configured snapshots beyond the session budget must not be retained"
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn dependency_edits_republish_consumers_and_hover_uses_latest_revision() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("applepie-lsp-dependency-{nonce}"));
        let geometry = base.join("geometry");
        let orchard = base.join("orchard");
        fs::create_dir_all(geometry.join("src/geometry")).unwrap();
        fs::create_dir_all(orchard.join("src/orchard")).unwrap();
        fs::write(geometry.join("src/geometry/__init__.py"), "").unwrap();
        fs::write(
            geometry.join("applepie.toml"),
            "[project]\nname = \"geometry\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        let dependency = geometry.join("src/geometry/api.py");
        let good_dependency = "def answer() -> int:\n    return 42\n";
        fs::write(&dependency, good_dependency).unwrap();
        fs::write(orchard.join("src/orchard/__init__.py"), "").unwrap();
        fs::write(
            orchard.join("applepie.toml"),
            concat!(
                "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
                "\n[dependencies]\ngeometry = { path = \"../geometry\" }\n",
            ),
        )
        .unwrap();
        let consumer = orchard.join("src/orchard/main.py");
        let consumer_source = "from geometry.api import answer\nvalue: int = answer()\n";
        fs::write(&consumer, consumer_source).unwrap();
        let dependency_uri = format!("file://{}", dependency.display());
        let consumer_uri = format!("file://{}", consumer.display());

        let open = |uri: &str, version: i64, text: &str| {
            Message::Notification(Notification {
                method: "textDocument/didOpen".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": version, "text": text}
                }),
            })
        };
        let change = |uri: &str, version: i64, text: &str| {
            Message::Notification(Notification {
                method: "textDocument/didChange".to_string(),
                params: json!({
                    "textDocument": {"uri": uri, "version": version},
                    "contentChanges": [{"text": text}],
                }),
            })
        };
        let publication_for = |messages: &[Message], uri: &str| {
            messages.iter().find_map(|message| match message {
                Message::Notification(notification)
                    if notification.params["uri"].as_str() == Some(uri) =>
                {
                    Some(notification.params.clone())
                }
                _ => None,
            })
        };
        let hover = |server: &mut Server| {
            let result = server.handle_message(Message::Request(Request {
                id: crate::jsonrpc::Id::Number(99),
                method: "textDocument/hover".to_string(),
                params: json!({
                    "textDocument": {"uri": consumer_uri},
                    "position": {"line": 1, "character": 19},
                }),
            }));
            let [Message::Response(response)] = result.outgoing.as_slice() else {
                panic!("hover did not produce one response")
            };
            response.result.clone().unwrap_or(Value::Null)
        };

        let mut server = Server::new();
        server.handle_message(open(&consumer_uri, 1, consumer_source));
        server.handle_message(open(&dependency_uri, 1, good_dependency));

        let bad_dependency = "def answer() -> str:\n    return \"bad\"\n";
        let changed = server.handle_message(change(&dependency_uri, 2, bad_dependency));
        assert_eq!(changed.outgoing.len(), 2);
        let consumer_publication = publication_for(&changed.outgoing, &consumer_uri).unwrap();
        assert_eq!(consumer_publication["diagnostics"][0]["code"], "AP2010");
        let runs_after_bad_publication = server.analysis_runs;
        assert_eq!(
            hover(&mut server)["contents"]["value"],
            "```python\nstr\n```"
        );
        assert_eq!(
            server.analysis_runs, runs_after_bad_publication,
            "configured hover must reuse an identical project snapshot"
        );

        let repaired = server.handle_message(change(&dependency_uri, 3, good_dependency));
        let consumer_publication = publication_for(&repaired.outgoing, &consumer_uri).unwrap();
        assert_eq!(consumer_publication["diagnostics"], json!([]));
        let runs_after_repair = server.analysis_runs;
        assert_eq!(
            hover(&mut server)["contents"]["value"],
            "```python\nint\n```"
        );
        assert_eq!(server.analysis_runs, runs_after_repair);

        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn configured_interface_mismatch_publishes_exact_related_location() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("applepie-lsp-related-{nonce}"));
        let package = base.join("src/app");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            base.join("applepie.toml"),
            "[project]\nname = \"app\"\nsource-root = \"src\"\n",
        )
        .unwrap();
        fs::write(package.join("__init__.py"), "").unwrap();
        let interface = package.join("api.pyi");
        fs::write(&interface, "def fetch(key: str) -> int:\n    ...\n").unwrap();
        let implementation = package.join("api.py");
        let source = "def fetch(key: int) -> str:\n    return \"bad\"\n";
        fs::write(&implementation, source).unwrap();
        let uri = format!("file://{}", implementation.display());
        let mut server = Server::new();
        server.replace_document(uri.clone(), source.into(), Some(1));

        let job = server.begin_analysis(&uri).unwrap();
        let actions = server.complete(job.execute());
        let [ServerAction::Send(Message::Notification(message))] = actions.as_slice() else {
            panic!("publish must be a notification");
        };
        let diagnostics = message.params["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        let diagnostic = &diagnostics[0];
        assert_eq!(
            diagnostic["range"]["start"],
            json!({"line": 0, "character": 0})
        );
        assert_eq!(
            diagnostic["range"]["end"],
            json!({"line": 0, "character": 3})
        );
        assert_eq!(
            diagnostic["data"]["ruleId"],
            "AP-RULE-INTERFACE-CONTRACT-001"
        );
        assert!(diagnostic["data"]["remedy"]
            .as_str()
            .unwrap()
            .contains("match the interface"));
        let related = diagnostic["relatedInformation"].as_array().unwrap();
        assert_eq!(related.len(), 1);
        assert!(related[0]["location"]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/api.pyi"));
        assert_eq!(
            related[0]["location"]["range"]["start"],
            json!({"line": 0, "character": 0})
        );
        assert_eq!(
            related[0]["location"]["range"]["end"],
            json!({"line": 0, "character": 3})
        );
        let _ = fs::remove_dir_all(base);
    }
}
