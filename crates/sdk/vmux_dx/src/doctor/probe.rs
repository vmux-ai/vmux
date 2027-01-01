use std::env::consts;
use std::path::{Path, PathBuf};
use std::str;

use super::{BrowserRuntimeProbe, BrowserRuntimeState, DoctorProbeSnapshot};
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::platform::CefSdkCacheDir;
use std::process::Command;

impl From<(&Path, &Environment)> for DoctorProbeSnapshot {
    fn from((root, env): (&Path, &Environment)) -> Self {
        let capture = |program: &Path, args: &[&str]| -> Option<String> {
            Command::from(CommandSpec(&env, program, root))
                .args(args)
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        let rustc_version = capture(Path::new("rustc"), &["--version"]);
        let cargo_version = capture(Path::new("cargo"), &["--version"]);
        let nightly_toolchain =
            capture(Path::new("rustup"), &["toolchain", "list"]).and_then(|list| {
                list.lines()
                    .map(str::trim)
                    .find(|line| line.starts_with("nightly"))
                    .map(str::to_owned)
            });
        let local_dylint = root.join(".vmux/dylint/bin/cargo-dylint");
        let cargo_dylint_version = if local_dylint.is_file() {
            capture(&local_dylint, &["--version"])
        } else {
            capture(Path::new("cargo"), &["dylint", "--version"])
        };

        let mut cef_candidates = Vec::new();
        if let Some(explicit) = EnvVar::from((&env, "VMUX_CEF_SDK_CACHE")).0 {
            cef_candidates.push(PathBuf::from(explicit));
        }
        if let Some(home) = EnvVar::from((&env, "HOME"))
            .0
            .or_else(|| EnvVar::from((&env, "USERPROFILE")).0)
        {
            let xdg = EnvVar::from((&env, "XDG_CACHE_HOME")).0.map(PathBuf::from);
            cef_candidates.push(CefSdkCacheDir::from((Path::new(home), xdg.as_deref())).0);
        }
        cef_candidates.push(root.join(".vmux/cef-sdk"));
        let browser_runtime = match cef_candidates.into_iter().find(|path| path.is_dir()) {
            Some(found) => BrowserRuntimeProbe {
                platform: consts::OS.to_owned(),
                kind: "cef".to_owned(),
                state: BrowserRuntimeState::Ready,
                detail: format!("CEF SDK cache found at {}", found.display()),
                remediation: None,
            },
            None => BrowserRuntimeProbe::from((root, env)),
        };

        let (git_repo_detected, git_pre_push_hook) =
            match capture(Path::new("git"), &["rev-parse", "--git-common-dir"]) {
                Some(dir) => {
                    let common = PathBuf::from(&dir);
                    let resolved = if common.is_absolute() {
                        common
                    } else {
                        root.join(common)
                    };
                    let custom = capture(Path::new("git"), &["config", "--get", "core.hooksPath"])
                        .map(PathBuf::from);
                    let hooks_dir = match custom {
                        Some(path) if path.is_absolute() => path,
                        Some(path) => root.join(path),
                        None => resolved.join("hooks"),
                    };
                    (true, hooks_dir.join("pre-push").is_file())
                }
                None => (false, false),
            };
        let disk_available_bytes = Command::from(CommandSpec(&env, "df", root))
            .args(["-Pk"])
            .arg(root)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                let text = str::from_utf8(&out.stdout).ok()?;
                let blocks = text.lines().nth(1)?.split_whitespace().nth(3)?;
                blocks.parse::<u64>().ok()?.checked_mul(1024)
            });
        Self {
            rustc_version,
            cargo_version,
            nightly_toolchain,
            cargo_dylint_version,
            browser_runtime,
            git_repo_detected,
            git_pre_push_hook,
            disk_available_bytes,
        }
    }
}
