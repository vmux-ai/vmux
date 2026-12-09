use std::path::Path;

use serde_json::Value;
use vmux_ecs::event::{DiagSeverity, FileDiagnostic};

use crate::lsp::registry::{LintFormat, LinterSpec};

impl LintFormat {
    fn diag(
        line: u32,
        col: u32,
        end_col: u32,
        sev: DiagSeverity,
        msg: String,
        src: &str,
    ) -> FileDiagnostic {
        let start = col.saturating_sub(1);
        FileDiagnostic {
            line: line.saturating_sub(1),
            start_col: start,
            end_col: end_col.saturating_sub(1).max(start),
            severity: sev,
            message: msg,
            source: Some(src.into()),
        }
    }

    fn parse_ruff(stdout: &str) -> Vec<FileDiagnostic> {
        let Ok(arr) = serde_json::from_str::<Vec<Value>>(stdout) else {
            return vec![];
        };
        arr.iter()
            .filter_map(|v| {
                let loc = v.get("location")?;
                let row = loc.get("row")?.as_u64()? as u32;
                let col = loc.get("column")?.as_u64()? as u32;
                let end_col = v
                    .get("end_location")
                    .and_then(|e| e.get("column"))
                    .and_then(|c| c.as_u64())
                    .map(|c| c as u32)
                    .unwrap_or(col + 1);
                let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("");
                let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
                let message = if code.is_empty() {
                    msg.to_string()
                } else {
                    format!("{code}: {msg}")
                };
                Some(Self::diag(
                    row,
                    col,
                    end_col,
                    DiagSeverity::Warning,
                    message,
                    "ruff",
                ))
            })
            .collect()
    }

    fn parse_eslint(stdout: &str) -> Vec<FileDiagnostic> {
        let Ok(files) = serde_json::from_str::<Vec<Value>>(stdout) else {
            return vec![];
        };
        let mut out = Vec::new();
        for f in &files {
            let Some(msgs) = f.get("messages").and_then(|m| m.as_array()) else {
                continue;
            };
            for m in msgs {
                let line = m.get("line").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let col = m.get("column").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let end_col = m
                    .get("endColumn")
                    .and_then(|x| x.as_u64())
                    .map(|c| c as u32)
                    .unwrap_or(col + 1);
                let sev = match m.get("severity").and_then(|x| x.as_u64()).unwrap_or(1) {
                    2 => DiagSeverity::Error,
                    _ => DiagSeverity::Warning,
                };
                let rule = m.get("ruleId").and_then(|x| x.as_str()).unwrap_or("");
                let msg = m.get("message").and_then(|x| x.as_str()).unwrap_or("");
                let message = if rule.is_empty() {
                    msg.to_string()
                } else {
                    format!("{msg} ({rule})")
                };
                out.push(Self::diag(line, col, end_col, sev, message, "eslint"));
            }
        }
        out
    }

    fn parse_shellcheck(stdout: &str) -> Vec<FileDiagnostic> {
        let Ok(arr) = serde_json::from_str::<Vec<Value>>(stdout) else {
            return vec![];
        };
        arr.iter()
            .filter_map(|v| {
                let line = v.get("line")?.as_u64()? as u32;
                let col = v.get("column")?.as_u64()? as u32;
                let end_col = v
                    .get("endColumn")
                    .and_then(|x| x.as_u64())
                    .map(|c| c as u32)
                    .unwrap_or(col + 1);
                let sev = match v.get("level").and_then(|x| x.as_str()).unwrap_or("warning") {
                    "error" => DiagSeverity::Error,
                    "info" => DiagSeverity::Info,
                    "style" => DiagSeverity::Hint,
                    _ => DiagSeverity::Warning,
                };
                let code = v.get("code").and_then(|x| x.as_u64());
                let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("");
                let message = code
                    .map(|c| format!("SC{c}: {msg}"))
                    .unwrap_or_else(|| msg.to_string());
                Some(Self::diag(line, col, end_col, sev, message, "shellcheck"))
            })
            .collect()
    }

    fn diagnostics(self, stdout: &str) -> Vec<FileDiagnostic> {
        match self {
            Self::Ruff => Self::parse_ruff(stdout),
            Self::Eslint => Self::parse_eslint(stdout),
            Self::Shellcheck => Self::parse_shellcheck(stdout),
        }
    }
}

impl LinterSpec {
    const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

    pub fn run(
        &self,
        path: &Path,
        program: &Path,
        path_env: &std::ffi::OsStr,
    ) -> Vec<FileDiagnostic> {
        let mut command = std::process::Command::new(program);
        vmux_process::LoginShellEnvironment::apply_isolation(&mut command);
        let Ok(mut child) = command
            .args(&self.args)
            .arg("--")
            .arg(path)
            .env("PATH", path_env)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
        else {
            return Vec::new();
        };
        let stdout_handle = child.stdout.take().map(|pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(
                    &mut std::io::Read::take(pipe, Self::MAX_OUTPUT_BYTES),
                    &mut buf,
                );
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = std::io::Read::read_to_end(
                    &mut std::io::Read::take(pipe, Self::MAX_OUTPUT_BYTES),
                    &mut buf,
                );
                buf
            })
        });
        let deadline = std::time::Instant::now() + Self::TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let stdout = stdout_handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stderr = stderr_handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let Some(status) = status else {
            return Vec::new();
        };
        let diagnostics = self.format.diagnostics(&String::from_utf8_lossy(&stdout));
        if diagnostics.is_empty() && !status.success() {
            let stderr = String::from_utf8_lossy(&stderr);
            if !stderr.trim().is_empty() {
                tracing::debug!(
                    linter = %self.command,
                    code = ?status.code(),
                    "lint produced no diagnostics: {}",
                    stderr.trim()
                );
            }
        }
        diagnostics
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn ruff_json_parses() {
        let s = r#"[{"code":"F401","message":"unused import","location":{"row":3,"column":8},"end_location":{"row":3,"column":14}}]"#;
        let d = LintFormat::parse_ruff(s);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 2);
        assert_eq!(d[0].start_col, 7);
        assert_eq!(d[0].end_col, 13);
        assert_eq!(d[0].severity, DiagSeverity::Warning);
        assert!(d[0].message.starts_with("F401:"));
        assert_eq!(d[0].source.as_deref(), Some("ruff"));
    }

    #[test]
    fn eslint_json_parses_severity() {
        let s = r#"[{"filePath":"a.ts","messages":[{"ruleId":"no-unused","severity":2,"message":"x is unused","line":1,"column":5,"endColumn":6}]}]"#;
        let d = LintFormat::parse_eslint(s);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, DiagSeverity::Error);
        assert_eq!(d[0].line, 0);
        assert_eq!(d[0].start_col, 4);
        assert!(d[0].message.contains("no-unused"));
    }

    #[test]
    fn shellcheck_json_parses() {
        let s = r#"[{"file":"-","line":2,"column":1,"endColumn":5,"level":"warning","code":2086,"message":"Double quote"}]"#;
        let d = LintFormat::parse_shellcheck(s);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 1);
        assert!(d[0].message.starts_with("SC2086:"));
        assert_eq!(d[0].source.as_deref(), Some("shellcheck"));
    }

    #[test]
    fn empty_or_garbage_is_no_diagnostics() {
        assert!(LintFormat::parse_ruff("").is_empty());
        assert!(LintFormat::parse_eslint("not json").is_empty());
        assert!(LintFormat::parse_shellcheck("[]").is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn managed_linter_runs_via_store_resolution_and_path_env() {
        let tmp = tempfile::tempdir().unwrap();
        let store = crate::lsp::store::PackageStore::at(tmp.path());
        std::fs::create_dir_all(store.bin_dir()).unwrap();
        let helper = store.bin_dir().join("vmux-fake-ruff-helper");
        std::fs::write(
            &helper,
            "#!/bin/sh\nprintf '[{\"code\":\"F401\",\"message\":\"unused\",\"location\":{\"row\":1,\"column\":2},\"end_location\":{\"row\":1,\"column\":5}}]'\n",
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let binary = store.bin_dir().join("vmux-fake-ruff");
        std::fs::write(&binary, "#!/bin/sh\nexec vmux-fake-ruff-helper \"$@\"\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();

        let target = tmp.path().join("sample.py");
        std::fs::write(&target, "import os\n").unwrap();
        let spec: LinterSpec = serde_json::from_value(serde_json::json!({
            "extensions": ["py"],
            "command": "vmux-fake-ruff",
            "args": ["check"],
            "format": "Ruff",
        }))
        .unwrap();
        let crate::lsp::store::Resolution::Managed(program) = store.resolve_command(&spec.command)
        else {
            panic!("expected managed linter binary");
        };
        let diags = spec.run(&target, &program, &store.server_path_env());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, 0);
        assert_eq!(diags[0].start_col, 1);
        assert_eq!(diags[0].source.as_deref(), Some("ruff"));
    }
}
