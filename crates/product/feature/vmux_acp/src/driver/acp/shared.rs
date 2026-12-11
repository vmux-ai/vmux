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

use super::protocol::{AcpProjectionSenders, AcpStderrTail};
use super::terminal::AcpTerminals;
use crate::acp::workspace::WorkspaceLocation;

pub(crate) type AcpProcesses = ProcessRuntime;

static NEXT_RUNTIME_GENERATION: AtomicU64 = AtomicU64::new(1);

pub(crate) struct AcpShared {
    pub sid: String,
    runtime_generation: u64,
    cwd: Mutex<PathBuf>,
    profile: Mutex<Option<String>>,
    sidecar_dir: Mutex<Option<PathBuf>>,
    pub anchor: ProcessId,
    pub stream_tx: broadcast::Sender<ServiceMessage>,
    pub(super) projection: AcpProjectionSenders,
    pub(crate) projector_updates: watch::Sender<u64>,
    pub pending_perms: Mutex<HashMap<String, (u64, oneshot::Sender<ApprovalDecision>)>>,
    pub next_perm_token: AtomicU64,
    pub(super) terminals: AcpTerminals,
    pub(super) processes: AcpProcesses,
    pub cancel_requested: AtomicBool,
    pub(super) active_prompt_gen: AtomicU64,
    pub(super) stderr_tail: AcpStderrTail,
    startup_ready: AtomicBool,
    startup_error: Mutex<Option<String>>,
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
        Self {
            sid,
            runtime_generation: NEXT_RUNTIME_GENERATION.fetch_add(1, Ordering::Relaxed),
            cwd: Mutex::new(cwd),
            profile: Mutex::new(None),
            sidecar_dir: Mutex::new(None),
            anchor,
            stream_tx,
            projection,
            projector_updates: watch::channel(0).0,
            pending_perms: Mutex::new(HashMap::new()),
            next_perm_token: AtomicU64::new(1),
            terminals: AcpTerminals::default(),
            processes: processes.into(),
            cancel_requested: AtomicBool::new(false),
            active_prompt_gen: AtomicU64::new(0),
            stderr_tail: AcpStderrTail::default(),
            startup_ready: AtomicBool::new(false),
            startup_error: Mutex::new(None),
        }
    }

    pub(super) fn mark_startup_ready(&self) {
        tracing::info!(target: "acp", sid = %self.sid, "session established");
        self.startup_ready.store(true, Ordering::SeqCst);
        self.projection.startup_ready();
        self.projection.status(AgentRunStatus::Idle);
    }

    pub(super) fn startup_ready(&self) -> bool {
        self.startup_ready.load(Ordering::SeqCst)
    }

    pub(super) fn fail_startup(&self, error: String) {
        let mut failure = self.startup_error.lock().unwrap();
        *failure = Some(error.clone());
        self.projection.startup_failed();
        self.projection.status(AgentRunStatus::Errored(error));
    }

    pub(super) fn report_startup_exit(&self) {
        if self.startup_ready() {
            return;
        }
        let mut failure = self.startup_error.lock().unwrap();
        if failure.is_some() {
            return;
        }
        let error = format!("agent exited during startup{}", self.stderr_detail());
        *failure = Some(error.clone());
        self.projection.startup_failed();
        self.projection.status(AgentRunStatus::Errored(error));
    }

    pub(crate) fn snapshot_message(&self, messages: &[Message]) -> ServiceMessage {
        ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot {
            sid: self.sid.clone(),
            messages: messages.to_vec(),
        })
    }

    pub(crate) fn cwd(&self) -> PathBuf {
        self.cwd.lock().unwrap().clone()
    }

    pub(crate) fn set_cwd(&self, cwd: PathBuf) {
        *self.cwd.lock().unwrap() = cwd;
    }

    pub(crate) fn set_profile(&self, profile: Option<String>) {
        *self.profile.lock().unwrap() = profile;
    }

    pub(crate) fn profile(&self) -> Option<String> {
        self.profile.lock().unwrap().clone()
    }

    pub(crate) fn set_sidecar_dir(&self, dir: Option<PathBuf>) {
        *self.sidecar_dir.lock().unwrap() = dir;
    }

    pub(crate) fn sidecar_dir(&self) -> Option<PathBuf> {
        self.sidecar_dir.lock().unwrap().clone()
    }

    pub(crate) fn terminal_env(&self, requested: Vec<EnvVariable>) -> Vec<(String, String)> {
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
        if let Some(profile) = self.profile() {
            env.push(("VMUX_PROFILE".to_string(), profile));
        }
        if !env.iter().any(|(key, _)| key == "PATH")
            && let Some(dir) = self.sidecar_dir()
        {
            let dir_text = dir.to_string_lossy().into_owned();
            let existing = std::env::var("PATH").unwrap_or_default();
            let already_first = existing
                .split(':')
                .next()
                .is_some_and(|first| first == dir_text);
            let updated = if already_first {
                existing
            } else if existing.is_empty() {
                dir_text
            } else {
                format!("{dir_text}:{existing}")
            };
            env.push(("PATH".to_string(), updated));
        }
        env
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

    pub(crate) fn publish_workspace_change(&self, workspace: &WorkspaceLocation) {
        *self.cwd.lock().unwrap() = workspace.working_directory.clone();
        self.emit(ServiceMessage::Shared(SharedEvent::AcpWorkspaceChanged {
            sid: self.sid.clone(),
            name: workspace.name.clone(),
            branch: workspace.revision.clone(),
            cwd: workspace.working_directory.to_string_lossy().into_owned(),
            workspace_cwd: workspace.project_directory.to_string_lossy().into_owned(),
        }));
    }

    pub(crate) fn emit(&self, msg: ServiceMessage) {
        let _ = self.stream_tx.send(msg);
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

    pub(super) fn stderr_detail(&self) -> String {
        self.stderr_tail.detail(AcpStderrTail::SHOWN)
    }
}
