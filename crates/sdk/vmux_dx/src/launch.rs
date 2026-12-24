use crate::Assigned;
use crate::Attempt;
use crate::Completed;
use crate::ExecuteStep;
use crate::ExecutionSet;
use crate::InputRow;
use crate::Lease;
use crate::Mailbox;
use crate::NativeSubmitted;
use crate::Parallel;
use crate::Predecessor;
use crate::Predecessors;
use crate::Running;
use crate::Settings;
use crate::Started;
use crate::Step;
use crate::cli_package;
use crate::debug;
use crate::package;
use crate::repository::Checkout;
use crate::reset;
use crate::steps::CliCompileStep;
use crate::steps::CliPackageStep;
use crate::steps::DesktopPackageStep;
use crate::steps::InternalStep;
use crate::steps::ResetLayoutStep;
use crate::steps::StorageCheckStep;
use crate::steps::StorageCleanStep;
use crate::steps::StorageFinishStep;
use crate::steps::StoragePreflightStep;
use crate::steps::StorageStatusStep;
use crate::storage_runtime;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::path::PathBuf;
use vmux_ecs::OperationState;

pub(crate) struct LaunchPlugin;

impl bevy_app::Plugin for LaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, start.in_set(ExecuteStep::Start))
            .add_systems(
                Update,
                (
                    dispatch_storage_check,
                    dispatch_storage_preflight,
                    dispatch_storage_finish,
                    dispatch_storage_status,
                    dispatch_storage_clean,
                    dispatch_desktop_package,
                    dispatch_cli_compile,
                    dispatch_cli_package,
                    dispatch_reset_layout,
                    dispatch_internal_package,
                )
                    .chain()
                    .in_set(ExecutionSet::Dispatch),
            );
    }
}

fn start(
    steps: Query<
        (
            Entity,
            Has<debug::Request>,
            &ChildOf,
            Option<&Predecessor>,
            Option<&Predecessors>,
            Has<Parallel>,
            &Attempt,
        ),
        (With<Step>, Without<Running>, Without<Completed>),
    >,
    running: Query<(Entity, Has<Parallel>), With<Running>>,
    completed: Query<Entity, With<Completed>>,
    operations: Query<InputRow, Without<vmux_ecs::cli::CliResult>>,
    mailbox: Res<Mailbox>,
    reads: Query<&OperationState, With<crate::repository::Read>>,
    mut commands: Commands,
) {
    let any_running = !running.is_empty();
    let any_serial_running = running.iter().any(|(_, parallel)| !parallel);
    if any_serial_running
        || reads
            .iter()
            .any(|state| matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    let mut started_any = false;
    for (entity, requested, parent, predecessor, predecessors, parallel, attempt) in &steps {
        if !parallel && (any_running || started_any) {
            continue;
        }
        if predecessor.is_some_and(|previous| !completed.contains(previous.0)) {
            continue;
        }
        if predecessors
            .is_some_and(|deps| deps.0.iter().any(|previous| !completed.contains(*previous)))
        {
            continue;
        }
        let Ok((checkout, settings, _storage, lease, executable, state)) =
            operations.get(parent.parent())
        else {
            continue;
        };
        if *state != OperationState::Running {
            continue;
        };
        let mut captured_settings = settings.clone();
        if let Some(executable) = executable {
            captured_settings.0.set(
                "VMUX_DX_PROVIDER_EXECUTABLE",
                executable.path.as_path().as_os_str(),
            );
        }
        let mut step = commands.entity(entity);
        step.insert((
            Started {
                context: parent.parent(),
                attempt: attempt.0,
            },
            debug::Captured {
                root: parent.parent(),
                attempt: attempt.0,
            },
            checkout.clone(),
            captured_settings,
            Running,
            OperationState::Running,
        ));
        if requested {
            step.insert(debug::Lease(lease.map(|lease| lease.0.clone())));
        }
        mailbox.wake.unpark();
        started_any = true;
        if !parallel {
            break;
        }
    }
}

#[derive(SystemParam)]
struct StorageDispatcher<'w, 's> {
    loans: Query<'w, 's, &'static Lease>,
    commands: Commands<'w, 's>,
}

impl StorageDispatcher<'_, '_> {
    fn assign(&mut self, entity: Entity, started: &Started, request: storage_runtime::Request) {
        self.commands.entity(entity).insert((
            Assigned,
            request,
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(
                self.loans
                    .get(started.context)
                    .ok()
                    .map(|lease| lease.0.clone()),
            ),
        ));
    }
}

fn dispatch_storage_check(
    requests: Query<
        (Entity, &StorageCheckStep, &Started, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut dispatcher: StorageDispatcher,
) {
    for (entity, _, started, _) in &requests {
        dispatcher.assign(
            entity,
            started,
            storage_runtime::Request::new(storage_runtime::RequestKind::Check),
        );
    }
}

fn dispatch_storage_preflight(
    requests: Query<
        (Entity, &StoragePreflightStep, &Started, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut dispatcher: StorageDispatcher,
) {
    for (entity, _, started, _) in &requests {
        dispatcher.assign(
            entity,
            started,
            storage_runtime::Request::new(storage_runtime::RequestKind::Preflight),
        );
    }
}

fn dispatch_storage_finish(
    requests: Query<
        (Entity, &StorageFinishStep, &Started, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut dispatcher: StorageDispatcher,
) {
    for (entity, step, started, _) in &requests {
        dispatcher.assign(
            entity,
            started,
            storage_runtime::Request::finish(step.0.clone()),
        );
    }
}

fn dispatch_storage_status(
    requests: Query<
        (Entity, &StorageStatusStep, &Started, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut dispatcher: StorageDispatcher,
) {
    for (entity, _, started, _) in &requests {
        dispatcher.assign(
            entity,
            started,
            storage_runtime::Request::new(storage_runtime::RequestKind::Report),
        );
    }
}

fn dispatch_storage_clean(
    requests: Query<
        (Entity, &StorageCleanStep, &Started, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut dispatcher: StorageDispatcher,
) {
    for (entity, step, started, settings) in &requests {
        dispatcher.assign(
            entity,
            started,
            storage_runtime::Request::clean_targets(
                step.apply
                    || settings.0.get("VMUX_BUILD_STORAGE_APPLY")
                        == Some(std::ffi::OsStr::new("1")),
                step.allowed_targets.clone(),
            ),
        );
    }
}

fn dispatch_desktop_package(
    requests: Query<
        (Entity, &DesktopPackageStep, &Started, &Checkout, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut commands: Commands,
) {
    for (entity, step, started, _, _) in &requests {
        commands.trigger(package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: package::Desktop {
                profile: step.0.clone(),
            },
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn dispatch_cli_compile(
    requests: Query<
        (Entity, &CliCompileStep, &Started, &Checkout, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut commands: Commands,
) {
    for (entity, _, started, _, _) in &requests {
        commands.trigger(cli_package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: cli_package::Compile,
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn dispatch_cli_package(
    requests: Query<
        (Entity, &CliPackageStep, &Started, &Checkout, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut commands: Commands,
) {
    for (entity, step, started, _, _) in &requests {
        commands.trigger(cli_package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: cli_package::Package { preview: step.0 },
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn dispatch_reset_layout(
    requests: Query<
        (Entity, &ResetLayoutStep, &Started, &Checkout, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut commands: Commands,
) {
    for (entity, _, started, _, _) in &requests {
        commands.trigger(reset::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn dispatch_internal_package(
    requests: Query<
        (Entity, &InternalStep, &Started, &Checkout, &Settings),
        (With<Running>, Without<Assigned>, Without<NativeSubmitted>),
    >,
    mut commands: Commands,
) {
    for (entity, step, started, checkout, settings) in &requests {
        match step.task.as_str() {
            "package-binaries" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Binaries,
            }),
            "before-package" | "finalize-package" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Before {
                    app: PathBuf::from(
                        settings
                            .0
                            .get("VMUX_APP_BUNDLE")
                            .unwrap_or(std::ffi::OsStr::new("")),
                    ),
                    format: settings
                        .0
                        .get("CARGO_PACKAGER_FORMAT")
                        .unwrap_or(std::ffi::OsStr::new(""))
                        .to_owned(),
                    force: step.task == "finalize-package",
                },
            }),
            "verify-bundle" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Verify {
                    app: step
                        .arguments
                        .first()
                        .map(PathBuf::from)
                        .unwrap_or_default(),
                },
            }),
            "verify-web-bundle" => {
                let default_dir = crate::project_config::DxProjectConfig::load(&checkout.root)
                    .ok()
                    .and_then(|config| config.packaging.and_then(|pkg| pkg.web_bundle_dir))
                    .unwrap_or_else(|| "dist".into());
                commands.trigger(package::Requested {
                    entity,
                    context: started.context,
                    attempt: started.attempt,
                    input: package::Web {
                        directory: step
                            .arguments
                            .first()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| checkout.root.join(default_dir)),
                    },
                });
            }
            _ => continue,
        }
        commands.entity(entity).insert(Assigned);
    }
}
