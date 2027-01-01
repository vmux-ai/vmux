use super::Captured;
use super::Complete;
use super::DecideStage;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::requests::Run;
use super::requests::RunPhase;
use super::state::BranchSlot;
use super::state::CommitSlot;
use super::state::ProcessSlot;
use super::state::Target;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::RunProcess;
use crate::debug::jobs::ToolOutput;
use crate::environment::EnvVar;
use crate::execution::Failure;
use crate::platform::Host;
use crate::product::ProductMetadata;
use crate::steps::MissingArtifact;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use vmux_ecs::JobWake;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LaunchPhase {
    Select,
    Execute,
}

pub(super) struct LaunchPlugin;

impl bevy_app::Plugin for LaunchPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (LaunchPhase::Select, LaunchPhase::Execute)
                .chain()
                .in_set(DecideStage::Execute),
        )
        .add_systems(
            Update,
            (
                run_select,
                resolve_missing,
                inspect_missing_branch,
                report_missing,
            )
                .chain()
                .in_set(LaunchPhase::Select),
        )
        .add_systems(
            Update,
            (run_verify, run_execute, finish_run)
                .chain()
                .in_set(LaunchPhase::Execute),
        );
    }
}

fn inspect_missing_branch(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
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
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                CaptureOutput::from((
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                )),
                CommitSlot,
                true,
            )));
        }
        *phase = RunPhase::MissingReport;
        wake.0.wake_by_ref();
    }
}

fn report_missing(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, phase) = (row.entity, row.request, row.checkout, row.phase);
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
        commands.entity(entity).insert(Failed(Failure::from(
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
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Verify) {
            continue;
        }

        let Run { platform, .. } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !facts.live(entity) {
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
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        let Ok(target) = targets.get(entity) else {
            continue;
        };
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CaptureOutput::from((
                        &settings.0,
                        &checkout.root,
                        "codesign".into(),
                        vec![
                            "--verify".into(),
                            "--strict".into(),
                            target.0.as_os_str().into(),
                        ],
                    )),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            CaptureOutput::from((
                &settings.0,
                &checkout.root,
                "ps".into(),
                vec!["-axo".into(), "pid=,args=".into()],
            )),
            ProcessSlot,
            true,
        )));
        *phase = RunPhase::Execute;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn run_execute(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Execute) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !facts.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        let config = match crate::project_config::DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let Ok(target) = targets.get(entity) else {
            continue;
        };
        let mut environment = settings.0.clone();
        let (program, arguments) = if !bool::from(&config.targets) {
            environment.values.remove(OsStr::new("CEF_PATH"));
            (target.0.as_os_str().to_owned(), Vec::new())
        } else {
            let Ok(product) =
                ProductMetadata::try_from((&settings.0, &checkout.root)).map_err(|error| {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                })
            else {
                continue;
            };
            if Host::IS_MACOS
                && let Some(processes) = facts.command_output::<ProcessSlot>(entity)
                && let Some((pid, running)) = super::requests::ConflictingRunningApp::from((
                    request,
                    &product["VMUX_HOST_NAME"],
                    <(&str, &str)>::from(&config).1,
                    target.0.as_path(),
                    processes.as_str(),
                ))
                .0
            {
                let host = &product["VMUX_HOST_NAME"];
                let msg = format!(
                    "Another {profile} {host} app is already running ({}, pid {pid}); quit it before launching {}",
                    running.display(),
                    target.0.display()
                );
                commands.entity(entity).insert(Failed(Failure::from(msg)));
                continue;
            }
            <(OsString, Vec<OsString>)>::from(LaunchCommand {
                target: &target.0,
                is_macos: Host::IS_MACOS,
                environment: &mut environment,
            })
        };
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            RunProcess::from((&environment, checkout.root.as_path(), program, arguments)),
            (),
        )));
        *phase = RunPhase::Done;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn finish_run(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, phase) = (row.entity, row.phase);
        if *phase != RunPhase::Done || facts.pending(entity) {
            continue;
        }
        commands.entity(entity).insert(Complete);
    }
}

fn run_select(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    entries: Query<(&crate::local::Entry, &ChildOf)>,
    captured: Query<&Captured>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
        );
        if !matches!(*phase, RunPhase::Select)
            || request.platform != "desktop"
            || facts.pending(entity)
        {
            continue;
        }
        let Ok(product) =
            ProductMetadata::try_from((&settings.0, &checkout.root)).map_err(|error| {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
            })
        else {
            continue;
        };
        let prefix = format!("{} (", &product["VMUX_HOST_NAME"]);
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
            commands.write_message(crate::tui::ArtifactObserved {
                root: captured.root,
                path: latest.path.clone(),
                commit,
            });
        }
        commands.entity(entity).insert(Target(latest.path.clone()));
        *phase = RunPhase::Verify;
        wake.0.wake_by_ref();
    }
}

fn resolve_missing(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Missing) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        if request.allow_build {
            commands.entity(entity).insert((Complete, MissingArtifact));
            continue;
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            CaptureOutput::from((
                &settings.0,
                &checkout.root,
                "git".into(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"]
                    .map(OsString::from)
                    .into(),
            )),
            BranchSlot,
            true,
        )));
        *phase = RunPhase::MissingBranch;
        wake.0.wake_by_ref();
    }
}

struct LaunchCommand<'a> {
    target: &'a Path,
    is_macos: bool,
    environment: &'a mut crate::environment::Environment,
}

impl From<LaunchCommand<'_>> for (OsString, Vec<OsString>) {
    fn from(command: LaunchCommand<'_>) -> Self {
        if !command.is_macos {
            command.environment.values.remove(OsStr::new("CEF_PATH"));
            return (command.target.as_os_str().to_owned(), Vec::new());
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
            if let Some(value) = EnvVar::from((&command.environment, key)).0 {
                let mut argument = OsString::from(key);
                argument.push("=");
                argument.push(value);
                arguments.extend(["--env".into(), argument]);
            }
        }
        arguments.push(command.target.as_os_str().into());
        (OsString::from("open"), arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{EnvVar, Environment};

    #[test]
    fn linux_launch_executes_binary_directly_for_all_profiles() {
        let target = Path::new("/tmp/target/release/vmux_desktop");
        for _profile in ["dev", "local", "release"] {
            let mut environment = Environment::default();
            environment
                .values
                .insert(("CEF_PATH").into(), ("/tmp/cef").into());
            let (program, arguments) = <(OsString, Vec<OsString>)>::from(LaunchCommand {
                target,
                is_macos: false,
                environment: &mut environment,
            });
            assert_eq!(program, target.as_os_str());
            assert!(arguments.is_empty());
            assert!(EnvVar::from((&environment, "CEF_PATH")).0.is_none());
        }
    }

    #[test]
    fn macos_launch_uses_open_with_forwarded_environment() {
        let target = Path::new("/tmp/target/release/Vmux.app");
        let mut environment = Environment::default();
        environment
            .values
            .insert(("VMUX_PROFILE").into(), ("demo").into());
        let (program, arguments) = <(OsString, Vec<OsString>)>::from(LaunchCommand {
            target,
            is_macos: true,
            environment: &mut environment,
        });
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
