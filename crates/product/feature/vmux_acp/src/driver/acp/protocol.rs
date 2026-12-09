use std::collections::VecDeque;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;

use agent_client_protocol::schema::v1::PermissionOptionKind as Kind;
use agent_client_protocol::schema::v1::{
    Implementation, PermissionOption, PermissionOptionId, ReadTextFileRequest, SessionConfigOption,
    SessionModeState, SessionUpdate, WriteTextFileRequest,
};
use tokio::sync::oneshot;
use vmux_api::protocol::{AgentAttachment, AgentRunStatus, ApprovalDecision};
use vmux_api::session::RemoteApproval;
use vmux_ecs::channel::ChannelSender;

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
    events: ChannelSender<AcpProjectionEvent>,
}

impl AcpProjectionSenders {
    #[cfg(test)]
    pub(super) fn open_test() -> (
        Self,
        vmux_ecs::channel::AsyncChannel<AcpProjectionEvent>,
        tokio::sync::mpsc::UnboundedReceiver<()>,
    ) {
        let (wake_tx, wake_rx) = tokio::sync::mpsc::unbounded_channel();
        let (events, receiver) = vmux_ecs::channel::AsyncChannelOps::unbounded_with_waker(
            crate::acp::AcpWake::waker(wake_tx),
        );
        (Self { events }, receiver, wake_rx)
    }

    pub(crate) fn begin_history_replay(&self) {
        let _ = self.events.send(AcpProjectionEvent::BeginHistoryReplay);
    }

    pub(crate) fn session_update(&self, update: SessionUpdate) {
        let _ = self
            .events
            .send(AcpProjectionEvent::SessionUpdate(Box::new(update)));
    }

    pub(crate) fn finish_history_replay(&self, loaded: bool) {
        let _ = self
            .events
            .send(AcpProjectionEvent::FinishHistoryReplay { loaded });
    }

    pub(crate) fn request_snapshot(&self) {
        let _ = self.events.send(AcpProjectionEvent::RequestSnapshot);
    }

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

    pub(super) fn approval_requested(&self, approval: RemoteApproval) {
        let _ = self
            .events
            .send(AcpProjectionEvent::ApprovalRequested(approval));
    }

    pub(super) fn approval_resolved(&self, call_id: String) {
        let _ = self
            .events
            .send(AcpProjectionEvent::ApprovalResolved(call_id));
    }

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

    pub(super) fn resolve(&self, path: &std::path::Path) -> Option<PathBuf> {
        vmux_path::ScopedPath::resolve(&self.cwd, path)
            .ok()
            .map(vmux_path::ScopedPath::into_path_buf)
    }

    pub(super) fn read(&self, request: &ReadTextFileRequest) -> Result<String, String> {
        let path = self
            .resolve(&request.path)
            .ok_or("path outside session cwd")?;
        #[cfg(not(unix))]
        {
            let pre_meta = std::fs::symlink_metadata(&path)
                .map_err(|error| format!("read {}: {error}", path.display()))?;
            if !pre_meta.file_type().is_file() {
                return Err(format!("read {}: not a regular file", path.display()));
            }
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options
            .open(&path)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        let meta = file
            .metadata()
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        if !meta.file_type().is_file() {
            return Err(format!("read {}: not a regular file", path.display()));
        }
        if meta.len() > Self::MAX_READ_BYTES {
            return Err(format!(
                "read {}: exceeds maximum size of {} bytes",
                path.display(),
                Self::MAX_READ_BYTES
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len().min(Self::MAX_READ_BYTES) as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_READ_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| format!("read {}: {error}", path.display()))?;
        if bytes.len() as u64 > Self::MAX_READ_BYTES {
            return Err(format!(
                "read {}: exceeds maximum size of {} bytes",
                path.display(),
                Self::MAX_READ_BYTES
            ));
        }
        let text = String::from_utf8(bytes)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        Ok(AcpFileContents(text).slice(request.line, request.limit))
    }

    pub(super) fn write(&self, request: &WriteTextFileRequest) -> Result<(), String> {
        let path = self
            .resolve(&request.path)
            .ok_or("path outside session cwd")?;
        if request.content.len() as u64 > Self::MAX_READ_BYTES {
            return Err(format!(
                "write {}: exceeds maximum size of {} bytes",
                path.display(),
                Self::MAX_READ_BYTES
            ));
        }
        if let Ok(pre_meta) = std::fs::symlink_metadata(&path)
            && !pre_meta.file_type().is_file()
        {
            return Err(format!("write {}: not a regular file", path.display()));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("mkdir {}: {error}", parent.display()))?;
        }
        vmux_path::AtomicFile::write(&path, request.content.as_bytes())
            .map_err(|error| format!("write {}: {error}", path.display()))
    }
}

pub(super) struct AcpFileContents(pub(super) String);

impl AcpFileContents {
    pub(super) fn slice(&self, line: Option<u32>, limit: Option<u32>) -> String {
        if line.is_none() && limit.is_none() {
            return self.0.clone();
        }
        let start = line.unwrap_or(1).saturating_sub(1) as usize;
        let lines = self.0.lines().collect::<Vec<_>>();
        let end = limit
            .map(|limit| start.saturating_add(limit as usize).min(lines.len()))
            .unwrap_or(lines.len());
        lines.get(start..end).unwrap_or(&[]).join("\n")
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

impl AcpAgentInfo<'_> {
    pub(super) fn display_name(&self) -> Option<String> {
        let info = self.0?;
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

pub(super) struct AcpPermissionOptions<'a>(pub(super) &'a [PermissionOption]);

impl AcpPermissionOptions<'_> {
    pub(super) fn select(&self, decision: ApprovalDecision) -> Option<PermissionOptionId> {
        let preferred: &[Kind] = match decision {
            ApprovalDecision::Allow => &[Kind::AllowOnce],
            ApprovalDecision::Deny => &[Kind::RejectOnce, Kind::RejectAlways],
            ApprovalDecision::AllowAlways => &[Kind::AllowAlways],
        };
        preferred
            .iter()
            .find_map(|kind| self.0.iter().find(|option| &option.kind == kind))
            .map(|option| option.option_id.clone())
    }
}

pub(super) struct SafeVmuxCli;

impl SafeVmuxCli {
    const FORBIDDEN_CHARS: &[char] = &[
        ';', '|', '&', '$', '`', '<', '>', '\n', '\r', '\0', '(', ')', '{', '}',
    ];

    pub(super) fn allows(tool_name: &str, args_json: &str) -> bool {
        if !Self::is_shell_tool(tool_name) {
            return false;
        }
        let Some(tokens) = Self::extract_tokens(args_json) else {
            return false;
        };
        SafeVmuxTokens(&tokens).is_allowed()
    }

    fn is_shell_tool(name: &str) -> bool {
        let normalized = name.trim().to_ascii_lowercase();
        let parts = normalized
            .split(|c: char| c.is_ascii_whitespace() || matches!(c, '-' | '.' | ':' | '_'))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        matches!(
            parts.as_slice(),
            ["bash"]
                | ["shell"]
                | ["terminal"]
                | ["exec"]
                | ["execute", "command"]
                | ["run", "command"]
                | ["run", "shell", "command"]
                | ["exec", "command"]
                | ["shell", "command"]
                | ["run", "terminal", "cmd"]
                | ["run", "terminal", "command"]
        )
    }

    fn extract_tokens(args_json: &str) -> Option<Vec<String>> {
        let parsed: serde_json::Value = serde_json::from_str(args_json).ok()?;
        let object = parsed.as_object()?;
        let value = object
            .get("command")
            .or_else(|| object.get("cmd"))
            .or_else(|| object.get("args"))?;
        match value {
            serde_json::Value::String(command) => Self::tokenize_shell(command),
            serde_json::Value::Array(items) => {
                let mut tokens = Vec::with_capacity(items.len());
                for item in items {
                    let text = item.as_str()?;
                    if text.chars().any(|c| Self::FORBIDDEN_CHARS.contains(&c)) {
                        return None;
                    }
                    tokens.push(text.to_string());
                }
                (!tokens.is_empty()).then_some(tokens)
            }
            _ => None,
        }
    }

    fn tokenize_shell(command: &str) -> Option<Vec<String>> {
        if command.chars().any(|c| Self::FORBIDDEN_CHARS.contains(&c)) {
            return None;
        }
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut in_single = false;
        let mut in_double = false;
        let mut escaped = false;
        let mut has_token = false;
        for ch in command.chars() {
            if escaped {
                current.push(ch);
                escaped = false;
                has_token = true;
                continue;
            }
            match ch {
                '\\' if !in_single => {
                    escaped = true;
                }
                '\'' if !in_double => {
                    in_single = !in_single;
                    has_token = true;
                }
                '"' if !in_single => {
                    in_double = !in_double;
                    has_token = true;
                }
                c if c.is_ascii_whitespace() && !in_single && !in_double => {
                    if has_token {
                        tokens.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                other => {
                    current.push(other);
                    has_token = true;
                }
            }
        }
        if escaped || in_single || in_double {
            return None;
        }
        if has_token {
            tokens.push(current);
        }
        (!tokens.is_empty()).then_some(tokens)
    }
}

struct SafeVmuxTokens<'a>(&'a [String]);

impl SafeVmuxTokens<'_> {
    fn is_allowed(&self) -> bool {
        let Some((program, rest)) = self.0.split_first() else {
            return false;
        };
        if program != "vmux" {
            return false;
        }
        if rest.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "--inspect-snapshot" | "--out" | "--output" | "-o"
            ) || arg.starts_with("--inspect-snapshot=")
                || arg.starts_with("--out=")
                || arg.starts_with("--output=")
                || arg.starts_with("-o")
        }) {
            return false;
        }
        let mut idx = 0;
        while idx < rest.len() {
            let arg = rest[idx].as_str();
            if arg == "--json" {
                idx += 1;
            } else if matches!(arg, "--profile" | "--anchor") {
                if idx + 1 >= rest.len() {
                    return false;
                }
                idx += 2;
            } else if arg.starts_with("--profile=") || arg.starts_with("--anchor=") {
                idx += 1;
            } else {
                break;
            }
        }
        let sub = &rest[idx..];
        let first = sub.first().map(String::as_str);
        let second = sub.get(1).map(String::as_str);
        matches!(
            (first, second),
            (Some("ask"), _)
                | (Some("project"), Some("select"))
                | (Some("knowledge"), Some("search" | "read"))
                | (Some("browser"), Some("snapshot" | "history"))
                | (Some("layout"), Some("read"))
                | (Some("terminal"), Some("read"))
                | (Some("space"), Some("list"))
                | (Some("bookmark"), Some("list"))
                | (Some("settings"), Some("get"))
                | (Some("vault"), Some("status"))
                | (Some("ui"), Some("list"))
                | (Some("mcp"), Some("list" | "describe"))
        )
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
    const CAPACITY: usize = 50;
    pub(super) const SHOWN: usize = 8;

    pub(super) fn push(&self, line: String) {
        let mut tail = self.0.lock().unwrap();
        if tail.len() >= Self::CAPACITY {
            tail.pop_front();
        }
        tail.push_back(line);
    }

    pub(super) fn detail(&self, shown: usize) -> String {
        let tail = self.0.lock().unwrap();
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

    #[test]
    fn safe_vmux_tokens_reject_attached_short_output_flags() {
        for args in [
            vec![
                "vmux".to_string(),
                "browser".to_string(),
                "snapshot".to_string(),
                "-o/tmp/pwn".to_string(),
            ],
            vec![
                "vmux".to_string(),
                "browser".to_string(),
                "snapshot".to_string(),
                "-o=/tmp/pwn".to_string(),
            ],
        ] {
            assert!(!SafeVmuxTokens(&args).is_allowed());
        }
    }
}
