use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SandboxWrapped {
    pub(super) command: String,
    pub(super) args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SandboxFailure {
    ApplyFailed(String),
    PolicyDenied(String),
}

impl SandboxFailure {
    pub(super) fn into_message(self) -> String {
        match self {
            Self::ApplyFailed(detail) => format!("acp: sandbox failed to apply: {detail}"),
            Self::PolicyDenied(detail) => format!("acp: sandbox policy denied: {detail}"),
        }
    }

    pub(super) fn classify_exit(exit_code: Option<i32>, output: &str) -> Option<Self> {
        for raw_line in output.lines() {
            let line = raw_line.trim();
            if line.starts_with("sandbox-exec:") {
                return Some(Self::ApplyFailed(line.to_string()));
            }
        }
        let lower = output.to_ascii_lowercase();
        if matches!(exit_code, Some(64 | 65 | 71))
            && (lower.contains("sandbox-exec") || lower.contains("sandbox_apply"))
        {
            return Some(Self::ApplyFailed(output.trim().to_string()));
        }
        if matches!(exit_code, Some(code) if code != 0)
            && (lower.contains("operation not permitted") || lower.contains("permission denied"))
        {
            return Some(Self::PolicyDenied(output.trim().to_string()));
        }
        None
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct TerminalSandbox {
    writable_roots: Vec<PathBuf>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl TerminalSandbox {
    pub(super) const BINARY: &'static str = "/usr/bin/sandbox-exec";

    pub(super) fn from_env(session_cwd: &Path, env: &[(String, String)]) -> Self {
        let tmpdir = env
            .iter()
            .rev()
            .find(|(key, _)| key == "TMPDIR")
            .map(|(_, value)| PathBuf::from(value))
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| {
                std::env::var_os("TMPDIR")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(std::env::temp_dir);
        Self::new(session_cwd.to_path_buf(), Some(tmpdir))
    }

    pub(super) fn new(session_cwd: PathBuf, tmpdir: Option<PathBuf>) -> Self {
        let mut writable_roots = Vec::new();
        for candidate in [Some(session_cwd), tmpdir].into_iter().flatten() {
            let resolved = candidate.canonicalize().unwrap_or(candidate);
            if !writable_roots.contains(&resolved) {
                writable_roots.push(resolved);
            }
        }
        Self { writable_roots }
    }

    pub(super) fn policy(&self) -> String {
        let mut policy = String::from(
            "(version 1)\n\
             (deny default)\n\
             (allow process-exec*)\n\
             (allow process-fork)\n\
             (allow signal (target same-sandbox))\n\
             (allow sysctl-read)\n\
             (allow mach-lookup)\n\
             (allow ipc-posix-shm-read-data)\n\
             (allow file-read*)\n\
             (allow file-ioctl)\n\
             (allow file-write*\n\
             \x20   (literal \"/dev/null\")\n\
             \x20   (literal \"/dev/zero\")\n\
             \x20   (literal \"/dev/tty\")\n\
             \x20   (literal \"/dev/dtracehelper\")\n\
             \x20   (regex #\"^/dev/ttys[0-9]+$\")",
        );
        for index in 0..self.writable_roots.len() {
            policy.push_str(&format!(
                "\n    (subpath (param \"WRITABLE_ROOT_{index}\"))"
            ));
        }
        policy.push_str(")\n");
        policy
    }

    pub(super) fn seatbelt_args(&self, command: String, args: Vec<String>) -> Vec<String> {
        let mut wrapped = Vec::with_capacity(self.writable_roots.len() * 2 + args.len() + 4);
        wrapped.push("-p".to_string());
        wrapped.push(self.policy());
        for (index, root) in self.writable_roots.iter().enumerate() {
            wrapped.push("-D".to_string());
            wrapped.push(format!("WRITABLE_ROOT_{index}={}", root.to_string_lossy()));
        }
        wrapped.push("--".to_string());
        wrapped.push(command);
        wrapped.extend(args);
        wrapped
    }

    #[cfg(target_os = "macos")]
    pub(super) fn wrap(
        &self,
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        if !Path::new(Self::BINARY).is_file() {
            return Err(SandboxFailure::ApplyFailed(format!(
                "{} not found",
                Self::BINARY
            )));
        }
        Ok(SandboxWrapped {
            command: Self::BINARY.to_string(),
            args: self.seatbelt_args(command, args),
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn wrap(
        &self,
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        Ok(SandboxWrapped { command, args })
    }
}
