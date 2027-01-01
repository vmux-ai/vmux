use std::env;
use std::path::{Path, PathBuf};

use crate::platform::TerminalSandboxSpec;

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

impl TryFrom<(Option<i32>, &str)> for SandboxFailure {
    type Error = ();

    fn try_from((exit_code, output): (Option<i32>, &str)) -> Result<Self, Self::Error> {
        if exit_code == Some(0) {
            return Err(());
        }
        for raw_line in output.lines() {
            let line = raw_line.trim();
            if line.starts_with("sandbox-exec:") {
                return Ok(Self::ApplyFailed(line.to_string()));
            }
        }
        let lower = output.to_ascii_lowercase();
        if matches!(exit_code, Some(64 | 65 | 71))
            && (lower.contains("sandbox-exec") || lower.contains("sandbox_apply"))
        {
            return Ok(Self::ApplyFailed(output.trim().to_string()));
        }
        if matches!(exit_code, Some(code) if code != 0)
            && (lower.contains("operation not permitted") || lower.contains("permission denied"))
        {
            return Ok(Self::PolicyDenied(output.trim().to_string()));
        }
        Err(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TerminalSandbox {
    pub(crate) writable_roots: Vec<PathBuf>,
}

impl From<&Path> for TerminalSandbox {
    fn from(session_cwd: &Path) -> Self {
        Self::from((session_cwd.to_path_buf(), Some(env::temp_dir())))
    }
}

impl From<(PathBuf, Option<PathBuf>)> for TerminalSandbox {
    fn from((session_cwd, tmpdir): (PathBuf, Option<PathBuf>)) -> Self {
        let mut writable_roots = Vec::new();
        for candidate in [Some(session_cwd), tmpdir].into_iter().flatten() {
            let resolved = candidate.canonicalize().unwrap_or(candidate);
            if !writable_roots.contains(&resolved) {
                writable_roots.push(resolved);
            }
        }
        Self { writable_roots }
    }
}

impl TryFrom<(&TerminalSandbox, String, Vec<String>)> for SandboxWrapped {
    type Error = SandboxFailure;

    fn try_from(
        (sandbox, command, args): (&TerminalSandbox, String, Vec<String>),
    ) -> Result<Self, Self::Error> {
        Self::try_from(TerminalSandboxSpec {
            writable_roots: &sandbox.writable_roots,
            command,
            args,
        })
    }
}
