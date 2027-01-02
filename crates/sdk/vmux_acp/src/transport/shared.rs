use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(test)]
use std::task::Waker;

use agent_client_protocol::schema::v1::EnvVariable;
use tokio::sync::{broadcast, oneshot, watch};
use vmux_api::protocol::{AgentRunStatus, ApprovalDecision, ServiceMessage};
use vmux_ecs::ProcessId;
use vmux_path::SystemPathEnv;
use vmux_process::Runtime;

use super::protocol::{AcpProjectionSenders, AcpStderrTail, PromptCompletion};
use super::terminal::AcpTerminals;
use crate::AcpProjectionEvent;
use crate::platform::PathSeparator;

pub(crate) type AcpProcesses = Runtime;

static NEXT_RUNTIME_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(super) struct AcpStartupState {
    pub(super) ready: AtomicBool,
    pub(super) error: Mutex<Option<String>>,
    pub(super) stderr_tail: AcpStderrTail,
}

impl From<&AcpStartupState> for bool {
    fn from(startup: &AcpStartupState) -> Self {
        startup.ready.load(Ordering::SeqCst)
    }
}

pub(super) struct StartupReady<'a>(
    pub(super) &'a AcpStartupState,
    pub(super) &'a str,
    pub(super) &'a AcpProjectionSenders,
);

impl From<StartupReady<'_>> for () {
    fn from(StartupReady(startup, sid, projection): StartupReady<'_>) {
        tracing::info!(target: "acp", sid = %sid, "session established");
        startup.ready.store(true, Ordering::SeqCst);
        let _ = projection.events.send(AcpProjectionEvent::Startup(true));
        let _ = projection
            .events
            .send(AcpProjectionEvent::Status(AgentRunStatus::Idle));
    }
}

pub(super) struct StartupFailure<'a>(
    pub(super) &'a AcpStartupState,
    pub(super) &'a AcpProjectionSenders,
    pub(super) String,
);

impl From<StartupFailure<'_>> for () {
    fn from(StartupFailure(startup, projection, error): StartupFailure<'_>) {
        let mut failure = startup
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *failure = Some(error.clone());
        let _ = projection.events.send(AcpProjectionEvent::Startup(false));
        let _ = projection
            .events
            .send(AcpProjectionEvent::Status(AgentRunStatus::Errored(error)));
    }
}

pub(super) struct StartupExit<'a>(
    pub(super) &'a AcpStartupState,
    pub(super) &'a AcpProjectionSenders,
);

impl From<StartupExit<'_>> for () {
    fn from(StartupExit(startup, projection): StartupExit<'_>) {
        if bool::from(startup) {
            return;
        }
        let mut failure = startup
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if failure.is_some() {
            return;
        }
        let error = format!(
            "agent exited during startup{}",
            String::from(&startup.stderr_tail)
        );
        *failure = Some(error.clone());
        let _ = projection.events.send(AcpProjectionEvent::Startup(false));
        let _ = projection
            .events
            .send(AcpProjectionEvent::Status(AgentRunStatus::Errored(error)));
    }
}

#[derive(Default)]
pub(super) struct AcpPromptState {
    pub(super) active_gen: AtomicU64,
    pub(super) cancel_requested: AtomicBool,
}

pub(super) struct PromptBegin<'a>(
    pub(super) &'a AcpPromptState,
    pub(super) &'a AcpProjectionSenders,
);

impl From<PromptBegin<'_>> for u64 {
    fn from(PromptBegin(prompt, projection): PromptBegin<'_>) -> Self {
        let generation = prompt.active_gen.fetch_add(1, Ordering::SeqCst) + 1;
        prompt.cancel_requested.store(false, Ordering::SeqCst);
        let _ = projection
            .events
            .send(AcpProjectionEvent::Status(AgentRunStatus::Streaming));
        generation
    }
}

pub(super) struct PromptFinish<'a>(
    pub(super) &'a AcpPromptState,
    pub(super) &'a AcpProjectionSenders,
    pub(super) u64,
    pub(super) Option<String>,
);

impl From<PromptFinish<'_>> for bool {
    fn from(PromptFinish(prompt, projection, generation, error): PromptFinish<'_>) -> Self {
        if prompt.active_gen.load(Ordering::SeqCst) != generation {
            return false;
        }
        let cancelled = prompt.cancel_requested.swap(false, Ordering::SeqCst);
        let _ = projection.events.send(AcpProjectionEvent::RequestSnapshot);
        let _ = projection
            .events
            .send(AcpProjectionEvent::Status(AgentRunStatus::from(
                PromptCompletion { cancelled, error },
            )));
        true
    }
}

pub(crate) struct AcpEnvState {
    pub(crate) cwd: Mutex<PathBuf>,
    pub(super) profile: Mutex<Option<String>>,
    pub(super) sidecar_dir: Mutex<Option<PathBuf>>,
    pub(super) anchor: ProcessId,
}

pub(super) struct TerminalEnv<'a>(pub(super) &'a AcpEnvState, pub(super) Vec<EnvVariable>);

impl From<TerminalEnv<'_>> for Vec<(String, String)> {
    fn from(TerminalEnv(state, requested): TerminalEnv<'_>) -> Self {
        let mut env: Self = requested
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
        env.push(("VMUX_ANCHOR".to_string(), state.anchor.to_string()));
        if let Some(profile) = state
            .profile
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            env.push(("VMUX_PROFILE".to_string(), profile));
        }
        if !env.iter().any(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            && let Some(dir) = state
                .sidecar_dir
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        {
            let sep = PathSeparator::from(()).0;
            let dir_text = dir.to_string_lossy().into_owned();
            let existing = Option::<OsString>::from(SystemPathEnv)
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

pub(crate) struct AcpShared {
    pub sid: String,
    pub anchor: ProcessId,
    pub(crate) env: AcpEnvState,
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

impl From<&AcpShared> for PathBuf {
    fn from(shared: &AcpShared) -> Self {
        shared
            .env
            .cwd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(test)]
impl AcpShared {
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
}
