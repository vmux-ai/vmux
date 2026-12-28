use std::env::consts;
use std::path::{Path, PathBuf};
use std::str;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;

use super::{BrowserRuntimeProbe, BrowserRuntimeState, DoctorProbeSnapshot, DoctorSet, DoctorSpec};
use crate::Settings;
use crate::environment::{Environment, ProcessEnvironment};
use crate::platform::CefSdkCacheDir;

pub(super) struct ProbePlugin;

impl Plugin for ProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, probe.in_set(DoctorSet::Probe));
    }
}

impl From<(&Path, &Environment)> for DoctorProbeSnapshot {
    fn from((root, env): (&Path, &Environment)) -> Self {
        let capture = |program: &Path, args: &[&str]| -> Option<String> {
            env.command(program, root)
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
        if let Some(explicit) = env.get("VMUX_CEF_SDK_CACHE") {
            cef_candidates.push(PathBuf::from(explicit));
        }
        if let Some(home) = env.get("HOME").or_else(|| env.get("USERPROFILE")) {
            let xdg = env.get("XDG_CACHE_HOME").map(PathBuf::from);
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
        let disk_available_bytes = env
            .command("df", root)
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

fn probe(
    requests: Query<
        (Entity, &DoctorSpec, Option<&Settings>),
        (Without<DoctorProbeSnapshot>, Without<CliOutcome>),
    >,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    for (entity, spec, settings) in &requests {
        let env = settings.map_or(&process_env.0, |item| &item.0);
        let snapshot = DoctorProbeSnapshot::from((spec.root.as_path(), env));
        commands.entity(entity).insert(snapshot);
    }
}
