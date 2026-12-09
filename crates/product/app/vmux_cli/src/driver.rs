use std::io::{BufReader, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use vmux_api::browser::{AgentOpenBrowser, Url};
use vmux_api::protocol::{
    AgentCommandResult, AgentImage, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ServiceMessage,
};
use vmux_transport::service::{ServiceCodec, ServiceConnection};

pub struct CliRuntime;

impl CliRuntime {
    pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
        vmux_ecs::TokioRuntimeOps(&vmux_ecs::TokioRuntime::new())
            .handle()
            .block_on(future)
    }
}

pub(crate) struct CliOutcome {
    pub(crate) text: String,
    pub(crate) image: Option<AgentImage>,
    pub(crate) command_ok: bool,
}

pub(crate) struct CliIo;

struct BoundedInput<R>(R);

impl<R: Read> BoundedInput<R> {
    fn read_to_string(self, label: &str) -> Result<String, String> {
        let mut bytes = Vec::new();
        self.0
            .take(CliIo::MAX_INPUT_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| format!("cannot read {label}: {error}"))?;
        if bytes.len() as u64 > CliIo::MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {label}: exceeds maximum size of {} bytes",
                CliIo::MAX_INPUT_BYTES
            ));
        }
        String::from_utf8(bytes).map_err(|error| format!("cannot read {label}: {error}"))
    }
}

impl CliIo {
    const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;

    pub(crate) fn env_var(key: &str) -> Option<String> {
        std::env::var(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    pub(crate) fn read_file(path: &str) -> Result<String, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options
            .open(path)
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        if !metadata.file_type().is_file() {
            return Err(format!("cannot read {path}: not a regular file"));
        }
        if metadata.len() > Self::MAX_INPUT_BYTES {
            return Err(format!(
                "cannot read {path}: exceeds maximum size of {} bytes",
                Self::MAX_INPUT_BYTES
            ));
        }
        BoundedInput(file).read_to_string(path)
    }

    pub(crate) fn read_stdin() -> Result<String, String> {
        BoundedInput(std::io::stdin()).read_to_string("stdin")
    }

    pub(crate) fn absolute_path(raw: &str) -> Result<String, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        if let Some(url) = vmux_path::FileUrl::parse(trimmed) {
            let path = url
                .path()
                .ok_or_else(|| format!("invalid file URL: {trimmed}"))?;
            return Ok(path.to_string_lossy().into_owned());
        }
        if Path::new(trimmed).is_absolute() {
            return Ok(trimmed.to_string());
        }
        let cwd = std::env::current_dir()
            .map_err(|error| format!("cannot resolve current directory: {error}"))?;
        Ok(cwd.join(trimmed).to_string_lossy().into_owned())
    }

    pub(crate) fn save_image(path: &Path, bytes: &[u8]) -> Result<String, String> {
        vmux_path::AtomicFile::write(path, bytes)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }

    pub(crate) async fn send_command(
        request: AgentRequest,
        anchor: Option<ProcessId>,
        profile: Option<String>,
    ) -> Result<CliOutcome, String> {
        let request_id = AgentRequestId::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(65);
        let connection = tokio::time::timeout_at(
            deadline,
            ServiceConnection::connect_for_profile(profile.as_deref()),
        )
        .await
        .map_err(|_| "timed out connecting to vmux_service".to_string())?
        .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        tokio::time::timeout_at(
            deadline,
            connection.send(&ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            }),
        )
        .await
        .map_err(|_| "timed out sending agent command to vmux_service".to_string())?
        .map_err(|error| format!("cannot send agent command: {error}"))?;
        loop {
            let Some(message) = tokio::time::timeout_at(deadline, connection.recv())
                .await
                .map_err(|_| "vmux_service timed out waiting for command response".to_string())?
                .map_err(|error| format!("cannot read service response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => {
                    return match result {
                        AgentCommandResult::Ok => Ok(CliOutcome {
                            text: String::new(),
                            image: None,
                            command_ok: true,
                        }),
                        AgentCommandResult::Text(text) => Ok(CliOutcome {
                            text,
                            image: None,
                            command_ok: false,
                        }),
                        AgentCommandResult::Error(message) => Err(message),
                    };
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    pub(crate) async fn send_query(
        query: AgentRequest,
        out_path: Option<PathBuf>,
        profile: Option<String>,
    ) -> Result<CliOutcome, String> {
        let request_id = AgentRequestId::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(65);
        let connection = tokio::time::timeout_at(
            deadline,
            ServiceConnection::connect_for_profile(profile.as_deref()),
        )
        .await
        .map_err(|_| "timed out connecting to vmux_service".to_string())?
        .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        tokio::time::timeout_at(
            deadline,
            connection.send(&ClientMessage::AgentQuery { request_id, query }),
        )
        .await
        .map_err(|_| "timed out sending query to vmux_service".to_string())?
        .map_err(|error| format!("cannot send query: {error}"))?;
        loop {
            let Some(message) = tokio::time::timeout_at(deadline, connection.recv())
                .await
                .map_err(|_| "vmux_service timed out waiting for query response".to_string())?
                .map_err(|error| format!("cannot read query response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentQueryResult(mut result) if result.request_id == request_id => {
                    if result.is_error {
                        return Err(result.content);
                    }
                    if let (Some(target), Some(image)) = (out_path, result.image.as_mut()) {
                        let saved = Self::save_image(&target, &image.png)?;
                        image.path = saved;
                    }
                    return Ok(CliOutcome {
                        text: result.content,
                        image: result.image,
                        command_ok: false,
                    });
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    pub(crate) async fn run_mcp_execution(
        future: vmux_mcp::protocol::McpFuture,
    ) -> Result<CliOutcome, String> {
        let value = future.await?;
        let text = value
            .get("content")
            .and_then(|content| content.as_array())
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(|text| text.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| value.to_string());
        if value
            .get("isError")
            .and_then(|flag| flag.as_bool())
            .unwrap_or(false)
        {
            return Err(text);
        }
        let command_ok = text == "ok";
        Ok(CliOutcome {
            text,
            image: None,
            command_ok,
        })
    }

    pub(crate) fn send_browser_open(
        socket: &Path,
        url: &Url,
        source: Option<String>,
        anchor: Option<ProcessId>,
    ) -> Result<u8, String> {
        let mut stream = std::os::unix::net::UnixStream::connect(socket)
            .map_err(|error| format!("could not connect to Vmux; open the app first: {error}"))?;
        stream
            .set_read_timeout(Some(vmux_api::protocol::AGENT_REQUEST_TIMEOUT))
            .map_err(|error| error.to_string())?;
        stream
            .set_write_timeout(Some(vmux_api::protocol::AGENT_REQUEST_TIMEOUT))
            .map_err(|error| error.to_string())?;
        let request_id = AgentRequestId::new();
        let request = AgentRequest::encode(&AgentOpenBrowser {
            url: url.as_str().to_string(),
            source,
        })?;
        ServiceCodec::write_client_blocking(
            &mut stream,
            &ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            },
        )
        .map_err(|error| error.to_string())?;
        let deadline = std::time::Instant::now() + vmux_api::protocol::AGENT_REQUEST_TIMEOUT;
        let mut reader = BufReader::new(&mut stream);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for Vmux browser open response".into());
            }
            reader
                .get_mut()
                .set_read_timeout(Some(remaining))
                .map_err(|error| error.to_string())?;
            let Some(message) = ServiceCodec::read_service_blocking(&mut reader)
                .map_err(|error| error.to_string())?
            else {
                break;
            };
            let (received, result) = match message {
                ServiceMessage::AgentCommandResult { request_id, result } => (request_id, result),
                ServiceMessage::Error { message } => return Err(message),
                _ => continue,
            };
            if received != request_id {
                continue;
            }
            return match result {
                AgentCommandResult::Ok | AgentCommandResult::Text(_) => Ok(0),
                AgentCommandResult::Error(error) => Err(error),
            };
        }
        Err("Vmux disconnected before the browser request completed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_path_decodes_file_urls_and_resolves_relative_paths() {
        assert_eq!(
            CliIo::absolute_path("file:///work/repo/main.rs").unwrap(),
            "/work/repo/main.rs"
        );
        assert_eq!(
            CliIo::absolute_path("file:///work/my%20file.rs#L10").unwrap(),
            "/work/my file.rs"
        );
        assert_eq!(
            CliIo::absolute_path("/already/absolute.rs").unwrap(),
            "/already/absolute.rs"
        );
        let relative = CliIo::absolute_path("Cargo.toml").unwrap();
        assert!(Path::new(&relative).is_absolute());
        assert!(relative.ends_with("Cargo.toml"));
    }

    #[test]
    fn read_bounded_and_read_file_enforce_size_limit_and_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.md");
        std::fs::write(&file, "hello").unwrap();
        assert_eq!(CliIo::read_file(file.to_str().unwrap()).unwrap(), "hello");

        let oversized = vec![b'x'; CliIo::MAX_INPUT_BYTES as usize + 1];
        assert!(
            BoundedInput(oversized.as_slice())
                .read_to_string("stdin")
                .is_err()
        );

        let big_file = dir.path().join("big.md");
        std::fs::write(&big_file, &oversized).unwrap();
        assert!(CliIo::read_file(big_file.to_str().unwrap()).is_err());

        #[cfg(unix)]
        {
            let fifo = dir.path().join("pipe.md");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(CliIo::read_file(fifo.to_str().unwrap()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_image_writes_atomically_without_clobbering_symlink_target() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = dir.path().join("sentinel.png");
        std::fs::write(&sentinel, b"original").unwrap();
        let out = dir.path().join("nested").join("shot.png");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&sentinel, &out).unwrap();

        let saved = CliIo::save_image(&out, b"new-image").unwrap();
        assert_eq!(saved, out.to_string_lossy());
        assert_eq!(std::fs::read(&out).unwrap(), b"new-image");
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"original");
    }
}
