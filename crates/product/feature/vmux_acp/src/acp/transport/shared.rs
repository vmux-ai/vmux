use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(test)]
use std::task::Waker;

use agent_client_protocol::schema::v1::{EnvVariable, Plan, PlanEntryPriority, PlanEntryStatus};
use tokio::sync::{broadcast, oneshot, watch};
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision, ServiceMessage, SharedEvent};
use vmux_api::session::{Message, PlanEntryUpdate, PlanItemPriority, PlanItemStatus};
use vmux_ecs::ProcessId;
use vmux_process::ProcessRuntime;

use super::protocol::{AcpProjectionSenders, AcpStderrTail, PromptCompletion};
use super::terminal::AcpTerminals;
use crate::acp::workspace::WorkspaceLocation;
use crate::platform::PathSeparator;

pub(crate) type AcpProcesses = ProcessRuntime;

static NEXT_RUNTIME_GENERATION: AtomicU64 = AtomicU64::new(1);

pub(super) struct AcpStartupState {
    ready: AtomicBool,
    error: Mutex<Option<String>>,
    pub(super) stderr_tail: AcpStderrTail,
}

impl AcpStartupState {
    fn new() -> Self {
        Self {
            ready: AtomicBool::new(false),
            error: Mutex::new(None),
            stderr_tail: AcpStderrTail::default(),
        }
    }

    pub(super) fn mark_ready(&self, sid: &str, projection: &AcpProjectionSenders) {
        tracing::info!(target: "acp", sid = %sid, "session established");
        self.ready.store(true, Ordering::SeqCst);
        projection.startup_ready();
        projection.status(AgentRunStatus::Idle);
    }

    pub(super) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    pub(super) fn fail(&self, projection: &AcpProjectionSenders, error: String) {
        let mut failure = self
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *failure = Some(error.clone());
        projection.startup_failed();
        projection.status(AgentRunStatus::Errored(error));
    }

    pub(super) fn report_exit(&self, projection: &AcpProjectionSenders) {
        if self.is_ready() {
            return;
        }
        let mut failure = self
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if failure.is_some() {
            return;
        }
        let error = format!("agent exited during startup{}", self.stderr_detail());
        *failure = Some(error.clone());
        projection.startup_failed();
        projection.status(AgentRunStatus::Errored(error));
    }

    pub(super) fn stderr_detail(&self) -> String {
        self.stderr_tail.detail(AcpStderrTail::SHOWN)
    }
}

pub(super) struct AcpPromptState {
    pub(super) active_gen: AtomicU64,
    pub(super) cancel_requested: AtomicBool,
}

impl AcpPromptState {
    fn new() -> Self {
        Self {
            active_gen: AtomicU64::new(0),
            cancel_requested: AtomicBool::new(false),
        }
    }

    pub(super) fn begin(&self, projection: &AcpProjectionSenders) -> u64 {
        let generation = self.active_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_requested.store(false, Ordering::SeqCst);
        projection.status(AgentRunStatus::Streaming);
        generation
    }

    pub(super) fn finish(
        &self,
        projection: &AcpProjectionSenders,
        generation: u64,
        error: Option<String>,
    ) -> bool {
        if self.active_gen.load(Ordering::SeqCst) != generation {
            return false;
        }
        let cancelled = self.cancel_requested.swap(false, Ordering::SeqCst);
        projection.request_snapshot();
        projection.status(PromptCompletion { cancelled, error }.status());
        true
    }
}

pub(super) struct AcpEnvState {
    cwd: Mutex<PathBuf>,
    profile: Mutex<Option<String>>,
    sidecar_dir: Mutex<Option<PathBuf>>,
    anchor: ProcessId,
}

impl AcpEnvState {
    fn new(cwd: PathBuf, anchor: ProcessId) -> Self {
        Self {
            cwd: Mutex::new(cwd),
            profile: Mutex::new(None),
            sidecar_dir: Mutex::new(None),
            anchor,
        }
    }

    pub(super) fn cwd(&self) -> PathBuf {
        self.cwd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(super) fn set_cwd(&self, cwd: PathBuf) {
        *self
            .cwd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = cwd;
    }

    pub(super) fn set_profile(&self, profile: Option<String>) {
        *self
            .profile
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = profile;
    }

    pub(super) fn set_sidecar_dir(&self, dir: Option<PathBuf>) {
        *self
            .sidecar_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = dir;
    }

    pub(super) fn terminal_env(&self, requested: Vec<EnvVariable>) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = requested
            .into_iter()
            .filter(|var| {
                let upper = var.name.to_ascii_uppercase();
                !(upper.starts_with("LD_")
                    || upper.starts_with("DYLD_")
                    || matches!(
                        upper.as_str(),
                        "BASH_ENV"
                            | "ENV"
                            | "ZDOTDIR"
                            | "IFS"
                            | "PROMPT_COMMAND"
                            | "TMPDIR"
                            | "VMUX_ANCHOR"
                            | "VMUX_PROFILE"
                    ))
            })
            .map(|var| (var.name, var.value))
            .collect();
        env.push(("VMUX_ANCHOR".to_string(), self.anchor.to_string()));
        if let Some(profile) = self
            .profile
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            env.push(("VMUX_PROFILE".to_string(), profile));
        }
        if !env.iter().any(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            && let Some(dir) = self
                .sidecar_dir
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        {
            let sep = PathSeparator::from(()).0;
            let dir_text = dir.to_string_lossy().into_owned();
            let existing = vmux_path::Executable::system_path_env()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let already_first = existing
                .split(sep)
                .next()
                .is_some_and(|first| first == dir_text);
            let updated = if already_first {
                existing
            } else if existing.is_empty() {
                dir_text
            } else {
                format!("{dir_text}{sep}{existing}")
            };
            env.push(("PATH".to_string(), updated));
        }
        env
    }
}

pub(crate) struct AcpEventPublisher {
    sid: String,
    runtime_generation: u64,
    stream_tx: broadcast::Sender<ServiceMessage>,
}

impl AcpEventPublisher {
    pub(crate) fn emit(&self, msg: ServiceMessage) {
        let _ = self.stream_tx.send(msg);
    }

    pub(crate) fn snapshot_message(&self, messages: &[Message]) -> ServiceMessage {
        ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot {
            sid: self.sid.clone(),
            messages: messages.to_vec(),
        })
    }

    pub(crate) fn publish_session_title(&self, title: &str) {
        let unwrapped = vmux_api::protocol::AgentPromptEnvelope::new(title)
            .display()
            .unwrap_or(title)
            .trim();
        if unwrapped.is_empty() || unwrapped.contains("<vmux_handoff_context>") {
            return;
        }
        self.emit(ServiceMessage::AcpSessionTitleUpdated {
            sid: self.sid.clone(),
            title: unwrapped.to_string(),
        });
    }

    pub(crate) fn publish_session_plan(&self, plan: &Plan) {
        let mut entries = Vec::with_capacity(plan.entries.len());
        for entry in &plan.entries {
            let status = match entry.status {
                PlanEntryStatus::InProgress => PlanItemStatus::InProgress,
                PlanEntryStatus::Completed => PlanItemStatus::Completed,
                _ => PlanItemStatus::Pending,
            };
            let priority = match entry.priority {
                PlanEntryPriority::High => Some(PlanItemPriority::High),
                PlanEntryPriority::Medium => Some(PlanItemPriority::Medium),
                PlanEntryPriority::Low => Some(PlanItemPriority::Low),
                _ => None,
            };
            entries.push(PlanEntryUpdate {
                content: entry.content.clone(),
                status,
                priority,
                source_item_id: None,
            });
        }
        self.emit(ServiceMessage::AcpSessionPlanUpdated {
            sid: self.sid.clone(),
            generation: self.runtime_generation,
            provider: "acp".to_string(),
            conversation_id: self.sid.clone(),
            entries,
        });
    }

    pub(super) fn publish_config_selection_result(
        &self,
        request_id: u64,
        config_id: Option<&str>,
        value: &str,
        succeeded: bool,
    ) {
        self.emit(ServiceMessage::AcpSessionConfigSelectionResult {
            sid: self.sid.clone(),
            request_id,
            config_id: config_id.map(str::to_string),
            value: value.to_string(),
            succeeded,
        });
    }
}

pub(crate) struct AcpShared {
    pub sid: String,
    pub anchor: ProcessId,
    pub(super) env: AcpEnvState,
    pub stream_tx: broadcast::Sender<ServiceMessage>,
    pub(crate) events: AcpEventPublisher,
    pub(super) projection: AcpProjectionSenders,
    pub(crate) projector_updates: watch::Sender<u64>,
    pub pending_perms: Mutex<HashMap<String, (u64, oneshot::Sender<ApprovalDecision>)>>,
    pub next_perm_token: AtomicU64,
    pub(super) terminals: AcpTerminals,
    pub(super) processes: AcpProcesses,
    pub(super) prompt: AcpPromptState,
    pub(super) startup: AcpStartupState,
}

impl AcpShared {
    #[cfg(test)]
    pub(crate) fn new(
        sid: String,
        cwd: PathBuf,
        anchor: ProcessId,
        stream_tx: broadcast::Sender<ServiceMessage>,
        processes: impl Into<AcpProcesses>,
    ) -> Self {
        let (projection, _) = AcpProjectionSenders::open_with_waker(Waker::noop().clone());
        Self::with_projection(sid, cwd, anchor, stream_tx, processes, projection)
    }

    pub(crate) fn with_projection(
        sid: String,
        cwd: PathBuf,
        anchor: ProcessId,
        stream_tx: broadcast::Sender<ServiceMessage>,
        processes: impl Into<AcpProcesses>,
        projection: AcpProjectionSenders,
    ) -> Self {
        let runtime_generation = NEXT_RUNTIME_GENERATION.fetch_add(1, Ordering::Relaxed);
        Self {
            events: AcpEventPublisher {
                sid: sid.clone(),
                runtime_generation,
                stream_tx: stream_tx.clone(),
            },
            sid,
            anchor,
            env: AcpEnvState::new(cwd, anchor),
            stream_tx,
            projection,
            projector_updates: watch::channel(0).0,
            pending_perms: Mutex::new(HashMap::new()),
            next_perm_token: AtomicU64::new(1),
            terminals: AcpTerminals::default(),
            processes: processes.into(),
            prompt: AcpPromptState::new(),
            startup: AcpStartupState::new(),
        }
    }

    pub(crate) fn cwd(&self) -> PathBuf {
        self.env.cwd()
    }

    pub(crate) fn set_cwd(&self, cwd: PathBuf) {
        self.env.set_cwd(cwd);
    }

    pub(crate) fn snapshot_message(&self, messages: &[Message]) -> ServiceMessage {
        self.events.snapshot_message(messages)
    }

    pub(crate) fn publish_session_title(&self, title: &str) {
        self.events.publish_session_title(title);
    }

    pub(crate) fn publish_session_plan(&self, plan: &Plan) {
        self.events.publish_session_plan(plan);
    }

    pub(crate) fn publish_workspace_change(&self, workspace: &WorkspaceLocation) {
        self.env.set_cwd(workspace.working_directory.clone());
        self.events
            .emit(ServiceMessage::Shared(SharedEvent::AcpWorkspaceChanged {
                sid: self.sid.clone(),
                name: workspace.name.clone(),
                branch: workspace.revision.clone(),
                cwd: workspace.working_directory.to_string_lossy().into_owned(),
                workspace_cwd: workspace.project_directory.to_string_lossy().into_owned(),
            }));
    }

    pub(crate) fn emit(&self, msg: ServiceMessage) {
        self.events.emit(msg);
    }
}
