use super::Captured;
use super::Complete;
use super::DecideStage;
use super::Failed;
use super::IoWriter;
use super::queries::Facts;
use super::queries::Scope;
use super::requests::Run;
use super::requests::RunPhase;
use super::state::BranchSlot;
use super::state::CommitSlot;
use super::state::ProcessSlot;
use super::state::Target;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::RunProcess;
use crate::debug::jobs::ToolOutput;
use crate::execution::Failure;
use crate::platform::Host;
use crate::steps::MissingArtifact;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::Path;
use vmux_ecs::JobWake;

pub(super) struct LaunchPlugin;

impl bevy_app::Plugin for LaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                run_select,
                resolve_missing,
                inspect_missing_branch,
                report_missing,
                run_verify,
                run_execute,
                finish_run,
            )
                .chain()
                .in_set(DecideStage::Execute),
        );
    }
}

fn inspect_missing_branch(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::MissingBranch) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let Some(ToolOutput(output)) = facts.get::<_, BranchSlot>(entity) else {
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        if !output.status.success() || branch.trim().is_empty() {
            let mut previous = None;
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                ),
                CommitSlot,
                true,
            );
        }
        *phase = RunPhase::MissingReport;
        wake.0.wake_by_ref();
    }
}

fn report_missing(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut io: IoWriter,
) {
    for (entity, request, checkout, _, phase, _) in &mut requests {
        if !matches!(*phase, RunPhase::MissingReport) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let branch = facts.command_output::<BranchSlot>(entity);
        let commit = facts.command_output::<CommitSlot>(entity);
        let resolved = if let Some(branch) = branch {
            branch
        } else if let Some(commit) = &commit {
            commit.clone()
        } else {
            checkout
                .root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("unknown")
                .to_owned()
        };
        io.commands.entity(entity).insert(Failed(Failure::message(
            super::requests::MissingRunMessage::from((
                request,
                resolved.as_str(),
                commit.as_deref(),
            ))
            .0,
        )));
    }
}

fn run_verify(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    scope: Scope,
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Verify) {
            continue;
        }

        let Run { platform, .. } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !scope.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        if !Host::IS_MACOS {
            *phase = RunPhase::Execute;
            if *phase != previous_phase {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let mut previous = None;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let Ok(target) = targets.get(entity) else {
            continue;
        };
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "codesign".into(),
                vec![
                    "--verify".into(),
                    "--strict".into(),
                    target.0.as_os_str().into(),
                ],
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "ps".into(),
                vec!["-axo".into(), "pid=,args=".into()],
            ),
            ProcessSlot,
            true,
        );
        *phase = RunPhase::Execute;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn run_execute(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    scope: Scope,
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Execute) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !scope.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let Ok(target) = targets.get(entity) else {
            continue;
        };
        let mut environment = settings.0.clone();
        let (program, arguments) = if !config.targets.uses_macos_app_bundle() {
            environment.remove("CEF_PATH");
            (target.0.as_os_str().to_owned(), Vec::new())
        } else {
            let Ok(product) = settings.0.product(&checkout.root).map_err(|error| {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
            }) else {
                continue;
            };
            if Host::IS_MACOS
                && let Some(processes) = facts.command_output::<ProcessSlot>(entity)
                && let Some((pid, running)) = super::requests::ConflictingRunningApp::from((
                    request,
                    product.value("VMUX_HOST_NAME"),
                    config.targets.desktop_bin(&config.project.name),
                    target.0.as_path(),
                    processes.as_str(),
                ))
                .0
            {
                let host = product.value("VMUX_HOST_NAME");
                let msg = format!(
                    "Another {profile} {host} app is already running ({}, pid {pid}); quit it before launching {}",
                    running.display(),
                    target.0.display()
                );
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(msg)));
                continue;
            }
            LaunchCommand(&target.0).build(&mut environment)
        };
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RunProcess::new(&environment, &checkout.root, program, arguments),
            (),
            false,
        );
        *phase = RunPhase::Done;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn finish_run(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut io: IoWriter,
) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase != RunPhase::Done || facts.pending(entity) {
            continue;
        }
        io.commands.entity(entity).insert(Complete);
    }
}

fn run_select(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    entries: Query<(&crate::local::Entry, &ChildOf)>,
    captured: Query<&Captured>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Select)
            || request.platform != "desktop"
            || facts.pending(entity)
        {
            continue;
        }
        let Ok(product) = settings.0.product(&checkout.root).map_err(|error| {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
        }) else {
            continue;
        };
        let prefix = format!("{} (", product.value("VMUX_HOST_NAME"));
        let commit = facts.command_output::<CommitSlot>(entity);
        let expected = commit.as_ref().map(|head| format!("{prefix}{head}).app"));
        let latest = entries
            .iter()
            .filter(|(e, p)| p.parent() == entity && e.directory && !e.symlink)
            .filter(|(e, _)| {
                e.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        expected.as_deref().map_or_else(
                            || n.starts_with(&prefix) && n.ends_with(").app"),
                            |x| n == x,
                        )
                    })
            })
            .map(|(e, _)| e)
            .max_by_key(|e| e.modified);
        let Some(latest) = latest else {
            *phase = RunPhase::Missing;
            wake.0.wake_by_ref();
            continue;
        };
        if let Ok(captured) = captured.get(entity) {
            io.commands.write_message(crate::tui::ArtifactObserved::new(
                captured.root,
                latest.path.clone(),
                commit,
            ));
        }
        io.commands
            .entity(entity)
            .insert(Target(latest.path.clone()));
        *phase = RunPhase::Verify;
        wake.0.wake_by_ref();
    }
}

fn resolve_missing(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Missing) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        if request.allow_build {
            io.commands
                .entity(entity)
                .insert((Complete, MissingArtifact));
            continue;
        }
        let mut previous = None;
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "git".into(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"]
                    .map(OsString::from)
                    .into(),
            ),
            BranchSlot,
            true,
        );
        *phase = RunPhase::MissingBranch;
        wake.0.wake_by_ref();
    }
}

struct LaunchCommand<'a>(&'a Path);

impl LaunchCommand<'_> {
    fn build(
        &self,
        environment: &mut crate::environment::Environment,
    ) -> (OsString, Vec<OsString>) {
        self.build_for_os(Host::IS_MACOS, environment)
    }

    fn build_for_os(
        &self,
        is_macos: bool,
        environment: &mut crate::environment::Environment,
    ) -> (OsString, Vec<OsString>) {
        if !is_macos {
            environment.remove("CEF_PATH");
            return (self.0.as_os_str().to_owned(), Vec::new());
        }
        let mut arguments = Vec::new();
        for key in [
            "VMUX_PROFILE",
            "VMUX_TEST",
            "VMUX_DATA_DIR",
            "VMUX_REMOTE_RELAY_URL",
            "VMUX_ACCOUNT_HOST",
            "VMUX_ACCOUNT_PORT",
            "VMUX_LOCAL_QUIC_FINGERPRINT",
            "VMUX_RELEASE_FLAGS_ENDPOINT",
            "VMUX_RELEASE_FLAGS_ENVIRONMENT",
            "VMUX_FEATURE_ADMIN_ENDPOINT",
            "VMUX_FEATURE_ADMIN_ENVIRONMENT",
            "VMUX_FEATURE_ADMIN_TOKEN",
        ] {
            if let Some(value) = environment.get(key) {
                let mut argument = OsString::from(key);
                argument.push("=");
                argument.push(value);
                arguments.extend(["--env".into(), argument]);
            }
        }
        arguments.push(self.0.as_os_str().into());
        (OsString::from("open"), arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Environment;

    #[test]
    fn linux_launch_executes_binary_directly_for_all_profiles() {
        let target = Path::new("/tmp/target/release/vmux_desktop");
        for _profile in ["dev", "local", "release"] {
            let mut environment = Environment::current();
            environment.set("CEF_PATH", "/tmp/cef");
            let (program, arguments) = LaunchCommand(target).build_for_os(false, &mut environment);
            assert_eq!(program, target.as_os_str());
            assert!(arguments.is_empty());
            assert!(environment.get("CEF_PATH").is_none());
        }
    }

    #[test]
    fn macos_launch_uses_open_with_forwarded_environment() {
        let target = Path::new("/tmp/target/release/Vmux.app");
        let mut environment = Environment::current();
        environment.set("VMUX_PROFILE", "demo");
        let (program, arguments) = LaunchCommand(target).build_for_os(true, &mut environment);
        assert_eq!(program, OsString::from("open"));
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "--env" && pair[1] == "VMUX_PROFILE=demo")
        );
        assert_eq!(
            arguments.last().map(OsString::as_os_str),
            Some(target.as_os_str())
        );
    }
}
