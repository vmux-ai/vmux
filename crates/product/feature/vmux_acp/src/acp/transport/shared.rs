use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(test)]
use std::task::Waker;

use agent_client_protocol::schema::v1::EnvVariable;
use tokio::sync::{broadcast, oneshot, watch};
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision, ServiceMessage, SharedEvent};
use vmux_api::session::Message;
use vmux_ecs::ProcessId;
use vmux_path::Executable;
use vmux_process::Runtime;

use super::protocol::{AcpProjectionSenders, AcpStderrTail, PromptCompletion};
use super::terminal::AcpTerminals;
use crate::platform::PathSeparator;

pub(crate) type AcpProcesses = Runtime;

static NEXT_RUNTIME_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(super) struct AcpStartupState {
    ready: AtomicBool,
    error: Mutex<Option<String>>,
    pub(super) stderr_tail: AcpStderrTail,
}

impl AcpStartupState {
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

#[derive(Default)]
pub(super) struct AcpPromptState {
    pub(super) active_gen: AtomicU64,
    pub(super) cancel_requested: AtomicBool,
}

impl AcpPromptState {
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
    pub(super) cwd: Mutex<PathBuf>,
    pub(super) profile: Mutex<Option<String>>,
    pub(super) sidecar_dir: Mutex<Option<PathBuf>>,
    pub(super) anchor: ProcessId,
}

impl AcpEnvState {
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
            let existing = Executable::system_path_env()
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
    pub(crate) sid: String,
    pub(crate) runtime_generation: u64,
    pub(crate) stream_tx: broadcast::Sender<ServiceMessage>,
}

impl AcpEventPublisher {
    pub(super) fn publish_config_selection_result(
        &self,
        request_id: u64,
        config_id: Option<&str>,
        value: &str,
        succeeded: bool,
    ) {
        let _ = self
            .stream_tx
            .send(ServiceMessage::AcpSessionConfigSelectionResult {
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

impl
    From<(
        String,
        PathBuf,
        ProcessId,
        broadcast::Sender<ServiceMessage>,
        AcpProcesses,
        AcpProjectionSenders,
    )> for AcpShared
{
    fn from(
        (sid, cwd, anchor, stream_tx, processes, projection): (
            String,
            PathBuf,
            ProcessId,
            broadcast::Sender<ServiceMessage>,
            AcpProcesses,
            AcpProjectionSenders,
        ),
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
            env: AcpEnvState {
                cwd: Mutex::new(cwd),
                profile: Mutex::new(None),
                sidecar_dir: Mutex::new(None),
                anchor,
            },
            stream_tx,
            projection,
            projector_updates: watch::channel(0).0,
            pending_perms: Mutex::new(HashMap::new()),
            next_perm_token: AtomicU64::new(1),
            terminals: AcpTerminals::default(),
            processes,
            prompt: AcpPromptState::default(),
            startup: AcpStartupState::default(),
        }
    }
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
        Self::from((sid, cwd, anchor, stream_tx, processes.into(), projection))
    }

    pub(crate) fn cwd(&self) -> PathBuf {
        self.env
            .cwd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn set_cwd(&self, cwd: PathBuf) {
        *self
            .env
            .cwd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = cwd;
    }

    pub(crate) fn snapshot_message(&self, messages: &[Message]) -> ServiceMessage {
        ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot {
            sid: self.sid.clone(),
            messages: messages.to_vec(),
        })
    }

    pub(crate) fn emit(&self, msg: ServiceMessage) {
        let _ = self.stream_tx.send(msg);
    }
}
