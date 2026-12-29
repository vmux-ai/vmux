use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use agent_client_protocol::schema::v1::PermissionOptionKind as Kind;
#[cfg(test)]
use agent_client_protocol::schema::v1::SessionUpdate;
use agent_client_protocol::schema::v1::{
    Implementation, PermissionOption, PermissionOptionId, ReadTextFileRequest, SessionConfigOption,
    SessionModeState, WriteTextFileRequest,
};
use tokio::sync::oneshot;
use vmux_api::protocol::{AgentAttachment, AgentRunStatus, ApprovalDecision};
#[cfg(test)]
use vmux_api::session::RemoteApproval;
use vmux_ecs::channel::ChannelSender;
use vmux_path::BoundedFile;

#[cfg(test)]
use crate::acp::projection::{ApprovalDetailsQuery, ApprovalDetailsRequest};
use crate::acp::{AcpProjectionEvent, AcpSelectionSnapshot};

pub(crate) struct AcpConfigStateInput {
    pub(crate) config_options: Vec<SessionConfigOption>,
    pub(crate) modes: Option<SessionModeState>,
}

pub(crate) struct AcpSelectedConfigInput {
    pub(crate) config_id: Option<String>,
    pub(crate) value: String,
    pub(crate) config_options: Vec<SessionConfigOption>,
}

#[vmux_ecs::channels]
pub(crate) struct AcpProjectionSenders {
    pub(super) events: ChannelSender<AcpProjectionEvent>,
}

impl AcpProjectionSenders {
    #[cfg(test)]
    pub(super) fn open_test() -> (
        Self,
        vmux_ecs::channel::AsyncChannel<AcpProjectionEvent>,
        tokio::sync::mpsc::UnboundedReceiver<()>,
    ) {
        let (wake_tx, wake_rx) = tokio::sync::mpsc::unbounded_channel();
        let (events, receiver) =
            ChannelSender::unbounded_with_waker(crate::acp::AcpWake::waker(wake_tx));
        (Self { events }, receiver, wake_rx)
    }

    #[cfg(test)]
    pub(crate) fn begin_history_replay(&self) {
        let _ = self.events.send(AcpProjectionEvent::BeginHistoryReplay);
    }

    #[cfg(test)]
    pub(crate) fn session_update(&self, update: SessionUpdate) {
        let _ = self
            .events
            .send(AcpProjectionEvent::SessionUpdate(Box::new(update)));
    }

    #[cfg(test)]
    pub(crate) fn finish_history_replay(&self, loaded: bool) {
        let _ = self
            .events
            .send(AcpProjectionEvent::FinishHistoryReplay { loaded });
    }

    pub(crate) fn request_snapshot(&self) {
        let _ = self.events.send(AcpProjectionEvent::RequestSnapshot);
    }

    #[cfg(test)]
    pub(super) fn agent_info(&self, name: String) {
        let _ = self.events.send(AcpProjectionEvent::AgentInfo(name));
    }

    pub(super) fn config_state(&self, input: AcpConfigStateInput) {
        let _ = self.events.send(AcpProjectionEvent::ConfigState(input));
    }

    pub(super) fn selected_config(&self, input: AcpSelectedConfigInput) {
        let _ = self.events.send(AcpProjectionEvent::SelectedConfig(input));
    }

    pub(super) fn status(&self, status: AgentRunStatus) {
        let _ = self.events.send(AcpProjectionEvent::Status(status));
    }

    #[cfg(test)]
    pub(super) fn approval_requested(&self, approval: RemoteApproval) {
        let _ = self
            .events
            .send(AcpProjectionEvent::ApprovalRequested(approval));
    }

    #[cfg(test)]
    pub(super) fn approval_resolved(&self, call_id: String) {
        let _ = self
            .events
            .send(AcpProjectionEvent::ApprovalResolved(call_id));
    }

    #[cfg(test)]
    pub(crate) fn approval_details(
        &self,
        query: ApprovalDetailsQuery,
        response: oneshot::Sender<Option<(String, String)>>,
    ) {
        let _ = self.events.send(AcpProjectionEvent::ApprovalDetails(
            ApprovalDetailsRequest { query, response },
        ));
    }

    pub(super) fn startup_ready(&self) {
        let _ = self.events.send(AcpProjectionEvent::Startup(true));
    }

    pub(super) fn startup_failed(&self) {
        let _ = self.events.send(AcpProjectionEvent::Startup(false));
    }

    pub(super) async fn selection_snapshot(&self) -> AcpSelectionSnapshot {
        let (response, receiver) = oneshot::channel();
        let _ = self
            .events
            .send(AcpProjectionEvent::SelectionSnapshot(response));
        receiver.await.unwrap_or_default()
    }
}

pub(crate) struct AcpPromptCommand {
    pub(crate) text: String,
    pub(crate) context: Option<String>,
    pub(crate) attachments: Vec<AgentAttachment>,
    pub(crate) preferred_mode: Option<String>,
}

pub(crate) struct AcpApprovalCommand {
    pub(crate) call_id: String,
    pub(crate) decision: ApprovalDecision,
}

pub(crate) struct AcpConfigCommand {
    pub(crate) request_id: u64,
    pub(crate) config_id: Option<String>,
    pub(crate) value: String,
}

#[derive(Clone)]
pub(super) struct AcpFsScope {
    pub(super) cwd: PathBuf,
}

impl AcpFsScope {
    const MAX_READ_BYTES: u64 = 16 * 1024 * 1024;

    pub(super) fn resolve(&self, path: &Path) -> Option<PathBuf> {
        vmux_path::ScopedPath::resolve(&self.cwd, path)
            .ok()
            .map(PathBuf::from)
    }

    #[cfg(test)]
    pub(super) fn read(&self, request: &ReadTextFileRequest) -> Result<String, String> {
        String::try_from(AcpReadTextFile(self, request))
    }
}

pub(super) struct AcpReadTextFile<'a>(
    pub(super) &'a AcpFsScope,
    pub(super) &'a ReadTextFileRequest,
);

impl TryFrom<AcpReadTextFile<'_>> for String {
    type Error = String;

    fn try_from(AcpReadTextFile(scope, request): AcpReadTextFile<'_>) -> Result<Self, Self::Error> {
        let path = scope
            .resolve(&request.path)
            .ok_or("path outside session cwd")?;
        let text = BoundedFile::read_regular_to_string(&path, AcpFsScope::MAX_READ_BYTES).map_err(
            |error| match error.kind() {
                std::io::ErrorKind::InvalidInput => {
                    format!("read {}: not a regular file", path.display())
                }
                _ => format!("read {}: {error}", path.display()),
            },
        )?;
        Ok(String::from(AcpFileSlice(
            &text,
            request.line,
            request.limit,
        )))
    }
}

pub(super) struct AcpWriteTextFile<'a>(
    pub(super) &'a AcpFsScope,
    pub(super) &'a WriteTextFileRequest,
);

impl TryFrom<AcpWriteTextFile<'_>> for () {
    type Error = String;

    fn try_from(
        AcpWriteTextFile(scope, request): AcpWriteTextFile<'_>,
    ) -> Result<Self, Self::Error> {
        let path = scope
            .resolve(&request.path)
            .ok_or("path outside session cwd")?;
        if request.content.len() as u64 > AcpFsScope::MAX_READ_BYTES {
            return Err(format!(
                "write {}: exceeds maximum size of {} bytes",
                path.display(),
                AcpFsScope::MAX_READ_BYTES
            ));
        }
        if let Ok(pre_meta) = path.symlink_metadata()
            && !pre_meta.file_type().is_file()
        {
            return Err(format!("write {}: not a regular file", path.display()));
        }
        if let Some(parent) = path.parent() {
            vmux_path::AtomicFile::ensure_parent(&path)
                .map_err(|error| format!("mkdir {}: {error}", parent.display()))?;
        }
        vmux_path::AtomicFile::write(&path, request.content.as_bytes())
            .map_err(|error| format!("write {}: {error}", path.display()))
    }
}

struct AcpFileSlice<'a>(&'a str, Option<u32>, Option<u32>);

impl From<AcpFileSlice<'_>> for String {
    fn from(AcpFileSlice(text, line, limit): AcpFileSlice<'_>) -> Self {
        if line.is_none() && limit.is_none() {
            return text.to_string();
        }
        let start = line.unwrap_or(1).saturating_sub(1) as usize;
        let lines = text.lines().collect::<Vec<_>>();
        let end = limit
            .map(|limit| start.saturating_add(limit as usize).min(lines.len()))
            .unwrap_or(lines.len());
        lines.get(start..end).unwrap_or(&[]).join("\n")
    }
}

#[cfg(test)]
pub(super) struct AcpFileContents(pub(super) String);

#[cfg(test)]
impl AcpFileContents {
    pub(super) fn slice(&self, line: Option<u32>, limit: Option<u32>) -> String {
        String::from(AcpFileSlice(&self.0, line, limit))
    }
}

pub(super) struct AcpAttachment<'a>(pub(super) &'a AgentAttachment);

impl AcpAttachment<'_> {
    pub(super) fn uri(&self) -> String {
        let path = &self.0.path;
        url::Url::from_file_path(path)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| format!("file://{path}"))
    }
}

pub(super) struct AcpAgentInfo<'a>(pub(super) Option<&'a Implementation>);

impl From<AcpAgentInfo<'_>> for Option<String> {
    fn from(info: AcpAgentInfo<'_>) -> Self {
        let info = info.0?;
        info.title
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let name = info.name.trim();
                (!name.is_empty()).then_some(name)
            })
            .map(str::to_string)
    }
}

#[cfg(test)]
impl AcpAgentInfo<'_> {
    pub(super) fn display_name(&self) -> Option<String> {
        Option::<String>::from(AcpAgentInfo(self.0))
    }
}

pub(super) struct AcpPermissionSelection<'a>(
    pub(super) &'a [PermissionOption],
    pub(super) ApprovalDecision,
);

impl From<AcpPermissionSelection<'_>> for Option<PermissionOptionId> {
    fn from(AcpPermissionSelection(options, decision): AcpPermissionSelection<'_>) -> Self {
        let preferred: &[Kind] = match decision {
            ApprovalDecision::Allow => &[Kind::AllowOnce],
            ApprovalDecision::Deny => &[Kind::RejectOnce, Kind::RejectAlways],
            ApprovalDecision::AllowAlways => &[Kind::AllowAlways],
        };
        preferred
            .iter()
            .find_map(|kind| options.iter().find(|option| &option.kind == kind))
            .map(|option| option.option_id.clone())
    }
}

#[cfg(test)]
pub(super) struct AcpPermissionOptions<'a>(pub(super) &'a [PermissionOption]);

#[cfg(test)]
impl AcpPermissionOptions<'_> {
    pub(super) fn select(&self, decision: ApprovalDecision) -> Option<PermissionOptionId> {
        Option::<PermissionOptionId>::from(AcpPermissionSelection(self.0, decision))
    }
}

pub(super) struct PromptCompletion {
    pub(super) cancelled: bool,
    pub(super) error: Option<String>,
}

impl PromptCompletion {
    pub(super) fn status(self) -> AgentRunStatus {
        if self.cancelled {
            AgentRunStatus::Interrupted
        } else if let Some(error) = self.error {
            AgentRunStatus::Errored(error)
        } else {
            AgentRunStatus::Idle
        }
    }
}

#[derive(Default)]
pub(super) struct AcpStderrTail(pub(super) Mutex<VecDeque<String>>);

impl AcpStderrTail {
    pub(super) const CAPACITY: usize = 50;
    pub(super) const SHOWN: usize = 8;

    pub(super) fn detail(&self, shown: usize) -> String {
        let tail = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let lines = tail
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();
        if lines.is_empty() {
            return String::new();
        }
        let start = lines.len().saturating_sub(shown);
        format!("\n\n{}", lines[start..].join("\n"))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn fs_scope_read_rejects_fifo_and_external_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "top-secret").unwrap();

        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let fifo = dir.path().join("pipe");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

        let scope = AcpFsScope {
            cwd: dir.path().canonicalize().unwrap(),
        };
        let link_err = scope
            .read(&ReadTextFileRequest::new(
                agent_client_protocol::schema::v1::SessionId::new("s"),
                link,
            ))
            .unwrap_err();
        assert!(!link_err.is_empty());
        let fifo_err = scope
            .read(&ReadTextFileRequest::new(
                agent_client_protocol::schema::v1::SessionId::new("s"),
                fifo,
            ))
            .unwrap_err();
        assert!(fifo_err.contains("not a regular file"), "got: {fifo_err}");
    }
}
