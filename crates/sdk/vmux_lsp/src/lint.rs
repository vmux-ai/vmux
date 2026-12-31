use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use vmux_api::lsp::{DiagSeverity, FileDiagnostic};
use vmux_process::LoginShellEnvironment;

use crate::platform::{LinterCommand, LinterOutput, LinterRunSpec};
use crate::registry::{LintFormat, LinterSpec};

struct LintDiag {
    line: u32,
    col: u32,
    end_col: u32,
    severity: DiagSeverity,
    message: String,
    source: &'static str,
}

impl From<LintDiag> for FileDiagnostic {
    fn from(diag: LintDiag) -> Self {
        let start = diag.col.saturating_sub(1);
        Self {
            line: diag.line.saturating_sub(1),
            start_col: start,
            end_col: diag.end_col.saturating_sub(1).max(start),
            severity: diag.severity,
            message: diag.message,
            source: Some(diag.source.into()),
        }
    }
}

struct RuffOutput<'a>(&'a str);

impl From<RuffOutput<'_>> for Vec<FileDiagnostic> {
    fn from(stdout: RuffOutput<'_>) -> Self {
        let Ok(arr) = serde_json::from_str::<Vec<Value>>(stdout.0) else {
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
                Some(FileDiagnostic::from(LintDiag {
                    line: row,
                    col,
                    end_col,
                    severity: DiagSeverity::Warning,
                    message,
                    source: "ruff",
                }))
            })
            .collect()
    }
}

struct EslintOutput<'a>(&'a str);

impl From<EslintOutput<'_>> for Vec<FileDiagnostic> {
    fn from(stdout: EslintOutput<'_>) -> Self {
        let Ok(files) = serde_json::from_str::<Vec<Value>>(stdout.0) else {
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
                let severity = match m.get("severity").and_then(|x| x.as_u64()).unwrap_or(1) {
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
                out.push(FileDiagnostic::from(LintDiag {
                    line,
                    col,
                    end_col,
                    severity,
                    message,
                    source: "eslint",
                }));
            }
        }
        out
    }
}

struct ShellcheckOutput<'a>(&'a str);

impl From<ShellcheckOutput<'_>> for Vec<FileDiagnostic> {
    fn from(stdout: ShellcheckOutput<'_>) -> Self {
        let Ok(arr) = serde_json::from_str::<Vec<Value>>(stdout.0) else {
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
                let severity = match v.get("level").and_then(|x| x.as_str()).unwrap_or("warning") {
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
                Some(FileDiagnostic::from(LintDiag {
                    line,
                    col,
                    end_col,
                    severity,
                    message,
                    source: "shellcheck",
                }))
            })
            .collect()
    }
}

impl LinterSpec {
    const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
    const TIMEOUT: Duration = Duration::from_secs(15);
}

pub struct LintDiagnostics(pub Vec<FileDiagnostic>);

impl From<(&LinterSpec, &Path, &Path, &OsStr)> for LintDiagnostics {
    fn from((spec, path, program, path_env): (&LinterSpec, &Path, &Path, &OsStr)) -> Self {
        let mut command = LinterCommand::from(program).0;
        let _ = LoginShellEnvironment::from(&mut command);
        command
            .args(&spec.args)
            .arg("--")
            .arg(path)
            .env("PATH", path_env);
        let Some(output) = LinterOutput::from(LinterRunSpec {
            command,
            timeout: LinterSpec::TIMEOUT,
            max_output_bytes: LinterSpec::MAX_OUTPUT_BYTES as usize,
        })
        .0
        else {
            return Self(Vec::new());
        };
        let (status, stdout, stderr) = (output.status, output.stdout, output.stderr);
        let text = String::from_utf8_lossy(&stdout);
        let diagnostics = match spec.format {
            LintFormat::Ruff => Vec::from(RuffOutput(&text)),
            LintFormat::Eslint => Vec::from(EslintOutput(&text)),
            LintFormat::Shellcheck => Vec::from(ShellcheckOutput(&text)),
        };
        if diagnostics.is_empty() && !status.success() {
            let stderr = String::from_utf8_lossy(&stderr);
            if !stderr.trim().is_empty() {
                tracing::debug!(
                    linter = %spec.command,
                    code = ?status.code(),
                    "lint produced no diagnostics: {}",
                    stderr.trim()
                );
            }
        }
        Self(diagnostics)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs::{self, Permissions};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn ruff_json_parses() {
        let s = r#"[{"code":"F401","message":"unused import","location":{"row":3,"column":8},"end_location":{"row":3,"column":14}}]"#;
        let d = Vec::from(RuffOutput(s));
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
        let d = Vec::from(EslintOutput(s));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, DiagSeverity::Error);
        assert_eq!(d[0].line, 0);
        assert_eq!(d[0].start_col, 4);
        assert!(d[0].message.contains("no-unused"));
    }

    #[test]
    fn shellcheck_json_parses() {
        let s = r#"[{"file":"-","line":2,"column":1,"endColumn":5,"level":"warning","code":2086,"message":"Double quote"}]"#;
        let d = Vec::from(ShellcheckOutput(s));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 1);
        assert!(d[0].message.starts_with("SC2086:"));
        assert_eq!(d[0].source.as_deref(), Some("shellcheck"));
    }

    #[test]
    fn empty_or_garbage_is_no_diagnostics() {
        assert!(Vec::from(RuffOutput("")).is_empty());
        assert!(Vec::from(EslintOutput("not json")).is_empty());
        assert!(Vec::from(ShellcheckOutput("[]")).is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn managed_linter_runs_via_store_resolution_and_path_env() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-lsp-lint").unwrap();
        let store = crate::store::PackageStore::from(tmp.path());
        let bin_dir = crate::store::PackageLayout::from(&store).bin_dir;
        fs::create_dir_all(&bin_dir).unwrap();
        let helper = bin_dir.join("vmux-fake-ruff-helper");
        fs::write(
            &helper,
            "#!/bin/sh\nprintf '[{\"code\":\"F401\",\"message\":\"unused\",\"location\":{\"row\":1,\"column\":2},\"end_location\":{\"row\":1,\"column\":5}}]'\n",
        )
        .unwrap();
        fs::set_permissions(&helper, Permissions::from_mode(0o755)).unwrap();
        let binary = bin_dir.join("vmux-fake-ruff");
        fs::write(&binary, "#!/bin/sh\nexec vmux-fake-ruff-helper \"$@\"\n").unwrap();
        fs::set_permissions(&binary, Permissions::from_mode(0o755)).unwrap();

        let target = tmp.path().join("sample.py");
        fs::write(&target, "import os\n").unwrap();
        let spec: LinterSpec = serde_json::from_value(serde_json::json!({
            "extensions": ["py"],
            "command": "vmux-fake-ruff",
            "args": ["check"],
            "format": "Ruff",
        }))
        .unwrap();
        let crate::store::Resolution::Managed(program) =
            crate::store::Resolution::from((&store, spec.command.as_str()))
        else {
            panic!("expected managed linter binary");
        };
        let diags = LintDiagnostics::from((
            &spec,
            target.as_path(),
            program.as_path(),
            crate::store::ServerPathEnv::from(&store).0.as_os_str(),
        ))
        .0;
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, 0);
        assert_eq!(diags[0].start_col, 1);
        assert_eq!(diags[0].source.as_deref(), Some("ruff"));
    }
}
