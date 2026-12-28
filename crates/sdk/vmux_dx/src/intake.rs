use crate::environment::ProcessEnvironment;
use crate::frontend_init::FrontendInitPlan;
use crate::project_config::{DxConfiguredProject, DxProjectConfig, ProjectConfigLoader};
use crate::repository::{Checkout, ConfiguredTarget};
use crate::scaffold::ScaffoldPlan;
use crate::serve::ServePlan;
use crate::storage::Storage;
use crate::{
    Accepted, Admission, Admitting, Attempt, Completion, ExecuteStep, IncomingFilter, IncomingRow,
    Result, Running, Settings, Stage, Started, Step, Validated, policy, signals, storage_runtime,
    tooling, workspace,
};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_ecs::{CreatedAt, Cwd, OperationBundle, OperationState};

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
    for (entity, invocation, dispatch, _) in &requests {
        if matches!(
            invocation.command.as_str(),
            "dx.help" | "dx.update" | "dx.new" | "dx.init"
        ) || !invocation.command.starts_with("dx.") && dispatch.is_none()
        {
            continue;
        }
        match signals::Signals::install() {
            Ok(scope) => {
                commands.insert_resource(scope);
                return;
            }
            Err(error) => {
                commands
                    .entity(entity)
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

type PrepData = (
    Entity,
    &'static CliInvocation,
    Option<&'static workspace::Dispatch>,
    &'static mut Checkout,
    &'static mut Settings,
);

type Prep<F> = (With<Preparing>, Without<CliOutcome>, F);

fn resolve(
    requests: Query<IncomingRow, IncomingFilter>,
    providers: Query<&workspace::Provider>,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, resolved_context) in &requests {
        if invocation.command.starts_with("dx.ci.")
            || invocation.command.starts_with("dx.workflow.")
        {
            continue;
        }
        if (invocation.command == "dx.update") || (invocation.command == "dx.tui") {
            continue;
        }
        let provider = dispatch.and_then(|dispatch| providers.get(dispatch.provider).ok());
        if !invocation.command.starts_with("dx.") && provider.is_none() {
            continue;
        }
        if invocation.command == "dx.help" {
            println!(
                "Vmux development commands: tui, setup, new, init, desktop, build, run, serve, bundle, example, stop, test, lint, check, wt, doctor, cache\nUse vmux <command> --help."
            );
            commands.entity(entity).insert(CliOutcome::default());
            continue;
        }
        let direct = match invocation.command.as_str() {
            "dx.new" => Some(ScaffoldPlan::execute_invocation(invocation)),
            "dx.init" => Some(FrontendInitPlan::execute_invocation(invocation)),
            _ => None,
        };
        if let Some(outcome) = direct {
            let result = outcome.map(|()| 0).map_err(|error| error.to_string());
            commands.entity(entity).insert(CliOutcome(result));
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
                    if std::fs::symlink_metadata(&path)
                        .is_ok_and(|metadata| metadata.file_type().is_symlink())
                    {
                        return Err("Workspace provider cache cannot use symlinks".into());
                    }
                }
                let parent = target
                    .parent()
                    .ok_or("Workspace provider cache path has no parent directory")?;
                std::fs::create_dir_all(parent)?;
                Ok(Checkout {
                    root: provider.root.clone(),
                    target,
                    build_target: Some(env!("VMUX_DX_HOST_TARGET").into()),
                })
            })(),
            None => match resolved_context {
                Some(checkout) => Ok(checkout.clone()),
                None => continue,
            },
        };
        let checkout = match resolved {
            Ok(checkout) => checkout,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        commands
            .entity(entity)
            .insert((Preparing, checkout, Settings(process_env.0.clone())));
    }
}

fn load_settings(
    mut requests: Query<PrepData, Prep<Without<SettingsLoaded>>>,
    configured: Query<&DxConfiguredProject>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        if dispatch.is_none()
            && let Err(error) = environment.load(&checkout.root)
        {
            commands
                .entity(entity)
                .insert(CliOutcome(Err(error.to_string())));
            continue;
        }
        let config = if dispatch.is_some() {
            Ok(DxProjectConfig::load(&checkout.root).unwrap_or_default())
        } else if ProjectConfigLoader::has_manifest(&checkout.root) {
            DxProjectConfig::load(&checkout.root)
        } else if let Some(configured) = configured.iter().next() {
            Ok(configured.0.clone())
        } else {
            DxProjectConfig::load(&checkout.root)
        };
        let config = match config {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        if ((invocation.command == "dx.build") || (invocation.command == "dx.run"))
            && config.targets.uses_macos_app_bundle()
            && let Err(error) = environment.product(&checkout.root)
        {
            commands
                .entity(entity)
                .insert(CliOutcome(Err(error.to_string())));
            continue;
        }
        commands.entity(entity).insert((config, SettingsLoaded));
    }
}

fn configure_target(
    mut requests: Query<PrepData, Prep<(With<SettingsLoaded>, Without<TargetConfigured>)>>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, mut checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        let website_serve = ServePlan::is_monorepo_website_serve(invocation, &checkout.root);
        let platform = if website_serve {
            Some("web")
        } else {
            vmux_ecs::cli::CliArgValue::from((invocation, "platform")).0
        };
        if (invocation.command == "dx.internal")
            && vmux_ecs::cli::CliArgValue::from((invocation, "task")).0 == Some("cli-release")
        {
            environment.remove("CARGO_BUILD_TARGET");
            environment.set(
                "CARGO_TARGET_DIR",
                crate::repository::CheckoutToolsRoot::from((&*checkout, &*environment))
                    .0
                    .join(".vmux/standalone")
                    .as_os_str(),
            );
        }
        if (website_serve
            || (platform == Some("web")
                && !(invocation.command == "dx.serve")
                && !(invocation.command == "dx.bundle")
                && !(invocation.command == "dx.release")
                && !(invocation.command == "dx.checks.release")))
            && !environment.present("CARGO_TARGET_DIR")
        {
            environment.set(
                "CARGO_TARGET_DIR",
                checkout.root.join("website/target").as_os_str(),
            );
        }
        if dispatch.is_none() {
            match ConfiguredTarget::try_from((
                checkout.root.as_path(),
                environment.get("CARGO_TARGET_DIR"),
                environment.get("CARGO_BUILD_TARGET"),
            )) {
                Ok(t) => (checkout.target, checkout.build_target) = (t.target, t.build_target),
                Err(e) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(e.to_string())));
                    continue;
                }
            }
        }
        commands.entity(entity).insert(TargetConfigured);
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
    for (entity, invocation, dispatch, checkout, mut settings) in &mut requests {
        let bypass_bootstrap = (invocation.command == "dx.cache.clean")
            || (invocation.command == "dx.cache.status")
            || (invocation.command == "dx.stop")
            || (invocation.command == "dx.reset-layout");
        if dispatch.is_none() && !bypass_bootstrap && !prepared.contains(entity) {
            commands.trigger(tooling::Requested {
                entity,
                checkout: checkout.clone(),
                environment: settings.0.clone(),
            });
            continue;
        }
        if dispatch.is_none() {
            settings
                .0
                .set("CARGO_TARGET_DIR", checkout.target.as_os_str());
        }
        commands.entity(entity).insert(ToolsPrepared);
    }
}

fn configure_settings(
    mut requests: Query<PrepData, Prep<(With<ToolsPrepared>, Without<SettingsConfigured>)>>,
    mut commands: Commands,
) {
    for (entity, invocation, _, checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        let website_serve = ServePlan::is_monorepo_website_serve(invocation, &checkout.root);
        let profile = if website_serve {
            Some("dev")
        } else if invocation.command == "dx.serve" {
            Some(if vmux_ecs::cli::CliFlag::from((invocation, "release")).0 {
                "release"
            } else {
                "dev"
            })
        } else if invocation.command == "dx.bundle" {
            Some(if vmux_ecs::cli::CliFlag::from((invocation, "debug")).0 {
                "dev"
            } else {
                "release"
            })
        } else if (invocation.command == "dx.release")
            || (invocation.command == "dx.checks.release")
        {
            Some("release")
        } else {
            vmux_ecs::cli::CliArgValue::from((invocation, "build-profile")).0
        };
        let platform = if website_serve {
            Some("web")
        } else {
            vmux_ecs::cli::CliArgValue::from((invocation, "platform")).0
        };
        if let Some(profile) = profile {
            environment.set("VMUX_BUILD_PROFILE", profile);
        } else if !environment.present("VMUX_BUILD_PROFILE") {
            environment.set("VMUX_BUILD_PROFILE", "dev");
        }
        if let Some(platform) = platform {
            environment.set("VMUX_DX_PLATFORM", platform);
        }
        if let Some(features) = vmux_ecs::cli::CliArgOsValue::from((invocation, "features")).0 {
            environment.set("VMUX_DESKTOP_FEATURE_SET", features.to_owned());
        }
        if let Some(profile) = vmux_ecs::cli::CliArgOsValue::from((invocation, "profile")).0 {
            environment.set("VMUX_PROFILE", profile);
        } else if !environment.present("VMUX_PROFILE") {
            environment.set("VMUX_PROFILE", "personal");
        }
        commands.entity(entity).insert(SettingsConfigured);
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
    for (entity, invocation, _, checkout, settings) in &mut requests {
        let environment = settings.0.clone();
        let storage = match policy::Policy::configured(&environment) {
            Ok(policy) => Storage::new(policy),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let Ok(operation) = OperationBundle::try_new(&invocation.command) else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Invalid development command".into())));
            continue;
        };
        if !validated
            .get(entity)
            .is_ok_and(|validated| validated.0 == checkout.target)
        {
            commands.entity(entity).insert((
                Admitting,
                operation.running(),
                checkout.clone(),
                storage,
                Settings(environment),
            ));
            commands.spawn((
                Step,
                Admission,
                Started {
                    context: entity,
                    attempt: 1,
                },
                ChildOf(entity),
                Attempt(1),
                Running,
                OperationState::Running,
                storage_runtime::Spec::new(storage_runtime::RequestKind::Validate),
                storage_runtime::Captured {
                    root: entity,
                    attempt: 1,
                },
                storage_runtime::Loan(None),
            ));
            continue;
        }
        commands.entity(entity).insert((
            Accepted,
            operation.running(),
            Name::new(invocation.command.clone()),
            CreatedAt::now(),
            Cwd(checkout.root.clone()),
            checkout.clone(),
            storage,
            Settings(environment),
        ));
    }
}
