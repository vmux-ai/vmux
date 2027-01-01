use std::fs;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_ecs::{CreatedAt, Cwd, OperationBundle, OperationState};

use crate::environment::{EnvFileLoaded, EnvPresent, EnvVar};
use crate::product::ProductMetadata;
use crate::project_config::{DxConfiguredProject, DxProjectConfig, HasProjectManifest};
use crate::repository::{Checkout, ConfiguredTarget};
use crate::{
    Accepted, Admission, Admitting, Attempt, Completion, ExecuteStep, IncomingFilter, IncomingRow,
    Result, Running, Settings, Stage, Started, Step, Validated, environment::ProcessEnvironment,
    frontend_init::FrontendInitPlan, policy, scaffold::ScaffoldExecution, serve::ServePlatform,
    signals, storage::Storage, storage_runtime, tooling, workspace,
};
use std::ffi::OsStr;

pub(crate) struct IntakePlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PrepareSet {
    Admit,
    Tools,
    Onboard,
    Configure,
}

impl bevy_app::Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
            .configure_sets(
                Update,
                (
                    PrepareSet::Admit,
                    PrepareSet::Tools,
                    PrepareSet::Onboard,
                    PrepareSet::Configure,
                )
                    .chain()
                    .in_set(ExecuteStep::Prepare),
            )
            .add_systems(
                Update,
                (normalize, initialize).chain().in_set(Stage::Initialize),
            )
            .add_systems(Update, admit.in_set(PrepareSet::Admit))
            .add_systems(
                Update,
                (resolve, load_settings, configure_target, ensure_tooling)
                    .chain()
                    .in_set(PrepareSet::Tools),
            )
            .add_systems(
                Update,
                (configure_settings, accept)
                    .chain()
                    .in_set(PrepareSet::Configure),
            );
    }
}

fn normalize(mut requests: Query<&mut CliInvocation, Without<CliOutcome>>) {
    for mut invocation in &mut requests {
        if invocation.command == "dx.desktop" {
            invocation.command = "dx.run".into();
        }
    }
}

fn initialize(
    requests: Query<IncomingRow, IncomingFilter>,
    signals: Option<Res<signals::Signals>>,
    mut commands: Commands,
) {
    if signals.is_some() {
        return;
    }
    for row in &requests {
        if matches!(
            row.invocation.command.as_str(),
            "dx.help" | "dx.update" | "dx.new" | "dx.init"
        ) || !row.invocation.command.starts_with("dx.") && row.dispatch.is_none()
        {
            continue;
        }
        match signals::Signals::try_from(()) {
            Ok(scope) => {
                commands.insert_resource(scope);
                return;
            }
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}

fn admit(
    mut completions: MessageReader<Completion>,
    steps: Query<(Option<&ChildOf>, &Cwd, Option<&Attempt>, Option<&Started>), With<Admission>>,
    pending: Query<(), With<Admitting>>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        let Ok((parent, path, attempt, started)) = steps.get(completion.entity) else {
            continue;
        };
        if !pending.contains(completion.context) {
            continue;
        };
        let valid = parent.is_some_and(|parent| parent.parent() == completion.context)
            && attempt.is_some_and(|attempt| attempt.0 == completion.attempt)
            && started.is_some_and(|started| {
                started.context == completion.context && started.attempt == completion.attempt
            });
        if !valid {
            commands.entity(completion.context).insert(CliOutcome(Err(
                "Development admission ownership changed".into(),
            )));
        } else if states
            .get(completion.context)
            .is_ok_and(|state| *state == OperationState::Canceled)
        {
            let code = (128 + crate::platform::SignalPending::from(()).0.unwrap_or(15)) as u8;
            commands
                .entity(completion.context)
                .insert(CliOutcome(Ok(code)));
        } else {
            match &completion.result {
                Ok(_) => {
                    commands
                        .entity(completion.context)
                        .insert(Validated(path.0.clone()));
                }
                Err(error) => {
                    commands
                        .entity(completion.context)
                        .insert(CliOutcome(Err(error.to_string())));
                }
            }
        }
        commands.entity(completion.context).remove::<Admitting>();
        commands.entity(completion.entity).despawn();
    }
}

#[derive(Component)]
pub(crate) struct Preparing;

#[derive(Component)]
struct SettingsLoaded;

#[derive(Component)]
struct TargetConfigured;

#[derive(Component)]
pub(crate) struct ToolsPrepared;

#[derive(Component)]
struct SettingsConfigured;

#[derive(QueryData)]
#[query_data(mutable)]
struct PrepData {
    entity: Entity,
    invocation: &'static CliInvocation,
    dispatch: Option<&'static workspace::Dispatch>,
    checkout: &'static mut Checkout,
    settings: &'static mut Settings,
}

#[derive(QueryFilter)]
struct Prep<F: QueryFilter> {
    _preparing: With<Preparing>,
    _no_outcome: Without<CliOutcome>,
    _extra: F,
}

fn resolve(
    requests: Query<IncomingRow, IncomingFilter>,
    providers: Query<&workspace::Provider>,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    for row in &requests {
        if row.invocation.command.starts_with("dx.ci.")
            || row.invocation.command.starts_with("dx.workflow.")
            || matches!(row.invocation.command.as_str(), "dx.update" | "dx.tui")
        {
            continue;
        }
        let provider = row
            .dispatch
            .and_then(|dispatch| providers.get(dispatch.provider).ok());
        if !row.invocation.command.starts_with("dx.") && provider.is_none() {
            continue;
        }
        if row.invocation.command == "dx.help" {
            println!(
                "Vmux development commands: tui, setup, new, init, desktop, build, run, serve, bundle, example, stop, test, lint, check, wt, doctor, cache\nUse vmux <command> --help."
            );
            commands.entity(row.entity).insert(CliOutcome::default());
            continue;
        }
        if let Some(outcome) = match row.invocation.command.as_str() {
            "dx.new" => Some(ScaffoldExecution::try_from(row.invocation).map(|_| ())),
            "dx.init" => Some(FrontendInitPlan::try_from(row.invocation).map(|_| ())),
            _ => None,
        } {
            commands
                .entity(row.entity)
                .insert(CliOutcome(outcome.map(|()| 0).map_err(|e| e.to_string())));
            continue;
        }
        let resolved: Result<Checkout> = match provider {
            Some(provider) => (|| {
                let target = provider
                    .root
                    .join(".vmux/providers")
                    .join(&provider.package);
                let mut path = provider.root.clone();
                let relative = target
                    .strip_prefix(&provider.root)
                    .map_err(|_| "Workspace provider cache path is outside repository root")?;
                for component in relative.components() {
                    path.push(component);
                    if fs::symlink_metadata(&path)
                        .is_ok_and(|metadata| metadata.file_type().is_symlink())
                    {
                        return Err("Workspace provider cache cannot use symlinks".into());
                    }
                }
                let parent = target
                    .parent()
                    .ok_or("Workspace provider cache path has no parent directory")?;
                fs::create_dir_all(parent)?;
                Ok(Checkout {
                    root: provider.root.clone(),
                    target,
                    build_target: Some(env!("VMUX_DX_HOST_TARGET").into()),
                })
            })(),
            None => match row.checkout {
                Some(checkout) => Ok(checkout.clone()),
                None => continue,
            },
        };
        let checkout = match resolved {
            Ok(checkout) => checkout,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        commands
            .entity(row.entity)
            .insert((Preparing, checkout, Settings(process_env.0.clone())));
    }
}

fn load_settings(
    mut requests: Query<PrepData, Prep<Without<SettingsLoaded>>>,
    configured: Query<&DxConfiguredProject>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let environment = &mut row.settings.0;
        if row.dispatch.is_none()
            && let Err(error) = EnvFileLoaded::try_from((&mut *environment, &row.checkout.root))
        {
            commands
                .entity(row.entity)
                .insert(CliOutcome(Err(error.to_string())));
            continue;
        }
        let config = if row.dispatch.is_some() {
            Ok(DxProjectConfig::try_from(&row.checkout.root).unwrap_or_default())
        } else if HasProjectManifest::from(row.checkout.root.as_path()).0 {
            DxProjectConfig::try_from(&row.checkout.root)
        } else if let Some(configured) = configured.iter().next() {
            Ok(configured.0.clone())
        } else {
            DxProjectConfig::try_from(&row.checkout.root)
        };
        let config = match config {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        if ((row.invocation.command == "dx.build") || (row.invocation.command == "dx.run"))
            && bool::from(&config.targets)
            && let Err(error) = ProductMetadata::try_from((&environment, &row.checkout.root))
        {
            commands
                .entity(row.entity)
                .insert(CliOutcome(Err(error.to_string())));
            continue;
        }
        commands.entity(row.entity).insert((config, SettingsLoaded));
    }
}

fn configure_target(
    mut requests: Query<PrepData, Prep<(With<SettingsLoaded>, Without<TargetConfigured>)>>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let environment = &mut row.settings.0;
        let website_serve =
            ServePlatform::try_from((row.invocation, row.checkout.root.as_path())).is_ok();
        let platform = if website_serve {
            Some("web")
        } else {
            CliArgValue::from((row.invocation, "platform")).0
        };
        if (row.invocation.command == "dx.internal")
            && CliArgValue::from((row.invocation, "task")).0 == Some("cli-release")
        {
            let dir = crate::repository::CheckoutToolsRoot::from((&*row.checkout, &*environment))
                .0
                .join(".vmux/standalone")
                .into_os_string();
            environment.values.remove(OsStr::new("CARGO_BUILD_TARGET"));
            environment.values.insert("CARGO_TARGET_DIR".into(), dir);
        }
        if (website_serve
            || (platform == Some("web")
                && !matches!(
                    row.invocation.command.as_str(),
                    "dx.serve" | "dx.bundle" | "dx.release" | "dx.checks.release"
                )))
            && !EnvPresent::from((&environment, "CARGO_TARGET_DIR")).0
        {
            let dir = row.checkout.root.join("website/target").into_os_string();
            environment.values.insert("CARGO_TARGET_DIR".into(), dir);
        }
        if row.dispatch.is_none() {
            match ConfiguredTarget::try_from((
                row.checkout.root.as_path(),
                EnvVar::from((&environment, "CARGO_TARGET_DIR")).0,
                EnvVar::from((&environment, "CARGO_BUILD_TARGET")).0,
            )) {
                Ok(t) => {
                    (row.checkout.target, row.checkout.build_target) = (t.target, t.build_target)
                }
                Err(e) => {
                    commands
                        .entity(row.entity)
                        .insert(CliOutcome(Err(e.to_string())));
                    continue;
                }
            }
        }
        commands.entity(row.entity).insert(TargetConfigured);
    }
}

fn ensure_tooling(
    mut requests: Query<
        PrepData,
        Prep<(
            With<TargetConfigured>,
            Without<ToolsPrepared>,
            Without<tooling::Waiting>,
        )>,
    >,
    prepared: Query<(), With<tooling::Checked>>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let bypass_bootstrap = matches!(
            row.invocation.command.as_str(),
            "dx.cache.clean" | "dx.cache.status" | "dx.stop" | "dx.reset-layout"
        );
        if row.dispatch.is_none() && !bypass_bootstrap && !prepared.contains(row.entity) {
            commands.trigger(tooling::Requested {
                entity: row.entity,
                checkout: row.checkout.clone(),
                environment: row.settings.0.clone(),
            });
            continue;
        }
        if row.dispatch.is_none() {
            let dir = row.checkout.target.as_os_str().to_os_string();
            row.settings.0.values.insert("CARGO_TARGET_DIR".into(), dir);
        }
        commands.entity(row.entity).insert(ToolsPrepared);
    }
}

fn configure_settings(
    mut requests: Query<PrepData, Prep<(With<ToolsPrepared>, Without<SettingsConfigured>)>>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let env = &mut row.settings.0;
        let website_serve =
            ServePlatform::try_from((row.invocation, row.checkout.root.as_path())).is_ok();
        let profile = if website_serve {
            Some("dev")
        } else {
            match row.invocation.command.as_str() {
                "dx.serve" if CliFlag::from((row.invocation, "release")).0 => Some("release"),
                "dx.serve" => Some("dev"),
                "dx.bundle" if CliFlag::from((row.invocation, "debug")).0 => Some("dev"),
                "dx.bundle" | "dx.release" | "dx.checks.release" => Some("release"),
                _ => CliArgValue::from((row.invocation, "build-profile")).0,
            }
        };
        let platform = if website_serve {
            Some("web")
        } else {
            CliArgValue::from((row.invocation, "platform")).0
        };
        if let Some(profile) = profile {
            env.values
                .insert("VMUX_BUILD_PROFILE".into(), profile.into());
        } else if !EnvPresent::from((&env, "VMUX_BUILD_PROFILE")).0 {
            env.values.insert("VMUX_BUILD_PROFILE".into(), "dev".into());
        }
        if let Some(platform) = platform {
            env.values
                .insert("VMUX_DX_PLATFORM".into(), platform.into());
        }
        if let Some(features) = CliArgOsValue::from((row.invocation, "features")).0 {
            env.values
                .insert("VMUX_DESKTOP_FEATURE_SET".into(), features.to_owned());
        }
        if let Some(profile) = CliArgOsValue::from((row.invocation, "profile")).0 {
            env.values.insert("VMUX_PROFILE".into(), profile.into());
        } else if !EnvPresent::from((&env, "VMUX_PROFILE")).0 {
            env.values.insert("VMUX_PROFILE".into(), "personal".into());
        }
        commands.entity(row.entity).insert(SettingsConfigured);
    }
}

fn accept(
    mut requests: Query<
        PrepData,
        Prep<(
            With<SettingsConfigured>,
            Without<Accepted>,
            Without<Admitting>,
        )>,
    >,
    validated: Query<&Validated>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let environment = row.settings.0.clone();
        let storage = match policy::Policy::try_from(&environment) {
            Ok(policy) => Storage::from(policy),
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let Ok(operation) = OperationBundle::try_new(&row.invocation.command) else {
            commands
                .entity(row.entity)
                .insert(CliOutcome(Err("Invalid development command".into())));
            continue;
        };
        if !validated
            .get(row.entity)
            .is_ok_and(|validated| validated.0 == row.checkout.target)
        {
            commands.entity(row.entity).insert((
                Admitting,
                operation.running(),
                row.checkout.clone(),
                storage,
                Settings(environment),
            ));
            commands.spawn((
                Step,
                Admission,
                Started {
                    context: row.entity,
                    attempt: 1,
                },
                ChildOf(row.entity),
                Attempt(1),
                Running,
                OperationState::Running,
                storage_runtime::Spec::from(storage_runtime::RequestKind::Validate),
                storage_runtime::Captured {
                    root: row.entity,
                    attempt: 1,
                },
                storage_runtime::Loan(None),
            ));
            continue;
        }
        commands.entity(row.entity).insert((
            Accepted,
            operation.running(),
            Name::new(row.invocation.command.clone()),
            CreatedAt(vmux_ecs::UnixMillis::now().0),
            Cwd(row.checkout.root.clone()),
            row.checkout.clone(),
            storage,
            Settings(environment),
        ));
    }
}
