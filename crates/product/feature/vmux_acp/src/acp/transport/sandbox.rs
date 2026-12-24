use std::path::{Path, PathBuf};

use crate::platform::{AcpPlatform, Host};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxWrapped {
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SandboxFailure {
    ApplyFailed(String),
    PolicyDenied(String),
}

impl From<SandboxFailure> for String {
    fn from(failure: SandboxFailure) -> Self {
        match failure {
            SandboxFailure::ApplyFailed(detail) => {
                format!("acp: sandbox failed to apply: {detail}")
            }
            SandboxFailure::PolicyDenied(detail) => {
                format!("acp: sandbox policy denied: {detail}")
            }
        }
    }
}

impl SandboxFailure {
    pub(super) fn classify_exit(exit_code: Option<i32>, output: &str) -> Option<Self> {
        if exit_code == Some(0) {
            return None;
        }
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
pub(crate) struct TerminalSandbox {
    pub(crate) writable_roots: Vec<PathBuf>,
}

impl TerminalSandbox {
    pub(super) fn from_env(session_cwd: &Path) -> Self {
        let tmpdir = std::env::var_os("TMPDIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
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

    pub(super) fn wrap(
        &self,
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        Host::wrap_terminal_sandbox(&self.writable_roots, command, args)
    }
}
