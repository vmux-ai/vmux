use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use vmux_api::protocol::{
    AgentCommandResult, AgentImage, AgentQueryResult, AgentRequest, ProcessId,
};
use vmux_transport::service::ServiceRpc;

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

impl TryFrom<AgentCommandResult> for CliOutcome {
    type Error = String;

    fn try_from(result: AgentCommandResult) -> Result<Self, Self::Error> {
        match result {
            AgentCommandResult::Ok => Ok(Self {
                text: String::new(),
                image: None,
                command_ok: true,
            }),
            AgentCommandResult::Text(text) => Ok(Self {
                text,
                image: None,
                command_ok: false,
            }),
            AgentCommandResult::Error(message) => Err(message),
        }
    }
}

impl TryFrom<(AgentQueryResult, Option<PathBuf>)> for CliOutcome {
    type Error = String;

    fn try_from(
        (mut result, out_path): (AgentQueryResult, Option<PathBuf>),
    ) -> Result<Self, Self::Error> {
        if result.is_error {
            return Err(result.content);
        }
        if let (Some(target), Some(image)) = (out_path, result.image.as_mut()) {
            image.path = CliIo::save_image(&target, &image.png)?;
        }
        Ok(Self {
            text: result.content,
            image: result.image,
            command_ok: false,
        })
    }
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
        let timeout = std::time::Duration::from_secs(65);
        tokio::time::timeout(
            timeout,
            ServiceRpc::new(profile, timeout).command(request, anchor),
        )
        .await
        .map_err(|_| "vmux_service timed out waiting for command response".to_string())?
        .and_then(CliOutcome::try_from)
    }

    pub(crate) async fn send_query(
        query: AgentRequest,
        out_path: Option<PathBuf>,
        profile: Option<String>,
    ) -> Result<CliOutcome, String> {
        let timeout = std::time::Duration::from_secs(65);
        tokio::time::timeout(timeout, ServiceRpc::new(profile, timeout).query(query))
            .await
            .map_err(|_| "vmux_service timed out waiting for query response".to_string())?
            .and_then(|result| CliOutcome::try_from((result, out_path)))
    }

    pub(crate) async fn run_mcp_execution(
        future: vmux_tool::ToolExecutionFuture,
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
