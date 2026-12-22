use crate::environment::Environment;
use crate::frontend_init::FrontendInitPlan;
use crate::platform::{DxPlatform, Host};
use crate::project_config::{DxConfiguredProject, DxProjectConfig, ProjectConfigLoader};
use crate::repository::{Checkout, ConfiguredTarget};
use crate::scaffold::ScaffoldPlan;
use crate::serve::ServePlan;
use crate::storage::Storage;
use crate::{
    Accepted, Admission, Admitting, Attempt, Completion, ExecuteStep, Incoming, Result, Running,
    Settings, Stage, Started, Step, Validated, policy, signals, storage_runtime, tooling,
    workspace,
};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliInvocationOps, CliResult};
use vmux_ecs::{CreatedAt, Cwd, Operation, OperationState};

pub(crate) struct IntakePlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PrepareSet {
    Tools,
    Onboard,
    Configure,
}

impl bevy_app::Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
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
        .add_systems(
            Update,
            (
                admit,
                (resolve, load_settings, configure_target, ensure_tooling).chain(),
            )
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

fn normalize(mut requests: Query<&mut CliInvocation, Without<CliResult>>) {
    for mut invocation in &mut requests {
        if CliInvocationOps(&invocation).is("dx.desktop") {
            invocation.command = "dx.run".into();
        }
    }
}

fn initialize(requests: Incoming, signals: Option<Res<signals::Signals>>, mut commands: Commands) {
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
                    .insert(CliResult(Err(error.to_string())));
            }
        }
    }
}

type Admissions<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ChildOf>,
        &'static Cwd,
        Option<&'static Attempt>,
        Option<&'static Started>,
    ),
    With<Admission>,
>;

fn admit(
    mut completions: MessageReader<Completion>,
    steps: Admissions,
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
            commands.entity(completion.context).insert(CliResult(Err(
                "Development admission ownership changed".into(),
            )));
        } else if states
            .get(completion.context)
            .is_ok_and(|state| *state == OperationState::Canceled)
        {
            let code = (128 + Host::signal_pending().unwrap_or(15)) as u8;
            commands
                .entity(completion.context)
                .insert(CliResult(Ok(code)));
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
                        .insert(CliResult(Err(error.to_string())));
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

type Preparations<'w, 's, F> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        Option<&'static workspace::Dispatch>,
        &'static mut Checkout,
        &'static mut Settings,
    ),
    (With<Preparing>, Without<CliResult>, F),
>;

fn resolve(requests: Incoming, providers: Query<&workspace::Provider>, mut commands: Commands) {
    for (entity, invocation, dispatch, resolved_context) in &requests {
        if invocation.command.starts_with("dx.ci.")
            || invocation.command.starts_with("dx.workflow.")
        {
            continue;
        }
        if CliInvocationOps(invocation).is("dx.update") || CliInvocationOps(invocation).is("dx.tui")
        {
            continue;
        }
        let provider = dispatch.and_then(|dispatch| providers.get(dispatch.provider).ok());
        if !invocation.command.starts_with("dx.") && provider.is_none() {
            continue;
        }
        if CliInvocationOps(invocation).is("dx.help") {
            println!(
                "Vmux development commands: tui, setup, new, init, desktop, build, run, serve, bundle, example, stop, test, lint, doctor, cache\nUse vmux <command> --help."
            );
            commands.entity(entity).insert(CliResult::default());
            continue;
        }
        let direct = match invocation.command.as_str() {
            "dx.new" => Some(ScaffoldPlan::execute_invocation(invocation)),
            "dx.init" => Some(FrontendInitPlan::execute_invocation(invocation)),
            _ => None,
        };
        if let Some(outcome) = direct {
            let result = outcome.map(|()| 0).map_err(|error| error.to_string());
            commands.entity(entity).insert(CliResult(result));
            continue;
        }
        let resolved: Result<Checkout> = match provider {
            Some(provider) => {
                let target = provider
                    .root
                    .join(".vmux/providers")
                    .join(&provider.package);
                let mut path = provider.root.clone();
                let mut refused = false;
                for component in target.strip_prefix(&provider.root).unwrap().components() {
                    path.push(component);
                    if std::fs::symlink_metadata(&path)
                        .is_ok_and(|metadata| metadata.file_type().is_symlink())
                    {
                        refused = true;
                        break;
                    }
                }
                if refused {
                    Err("Workspace provider cache cannot use symlinks".into())
                } else {
                    match std::fs::create_dir_all(target.parent().unwrap()) {
                        Ok(()) => Ok(Checkout {
                            root: provider.root.clone(),
                            target,
                            build_target: Some(env!("VMUX_DX_HOST_TARGET").into()),
                        }),
                        Err(error) => Err(error.into()),
                    }
                }
            }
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
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        commands
            .entity(entity)
            .insert((Preparing, checkout, Settings(Environment::current())));
    }
}

fn load_settings(
    mut requests: Preparations<Without<SettingsLoaded>>,
    configured: Option<Res<DxConfiguredProject>>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        if dispatch.is_none()
            && let Err(error) = environment.load(&checkout.root)
        {
            commands
                .entity(entity)
                .insert(CliResult(Err(error.to_string())));
            continue;
        }
        let config = if dispatch.is_some() {
            Ok(DxProjectConfig::load(&checkout.root).unwrap_or_default())
        } else if ProjectConfigLoader::has_manifest(&checkout.root) {
            DxProjectConfig::load(&checkout.root)
        } else if let Some(configured) = configured.as_deref() {
            Ok(configured.0.clone())
        } else {
            DxProjectConfig::load(&checkout.root)
        };
        let config = match config {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        if (CliInvocationOps(invocation).is("dx.build")
            || CliInvocationOps(invocation).is("dx.run"))
            && crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle()
            && let Err(error) = environment.product(&checkout.root)
        {
            commands
                .entity(entity)
                .insert(CliResult(Err(error.to_string())));
            continue;
        }
        commands.entity(entity).insert((config, SettingsLoaded));
    }
}

fn configure_target(
    mut requests: Preparations<(With<SettingsLoaded>, Without<TargetConfigured>)>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, mut checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        let website_serve = ServePlan::is_monorepo_website_serve(invocation, &checkout.root);
        let platform = if website_serve {
            Some("web")
        } else {
            CliInvocationOps(invocation).value("platform")
        };
        if CliInvocationOps(invocation).is("dx.internal")
            && CliInvocationOps(invocation).value("task") == Some("cli-release")
        {
            environment.remove("CARGO_BUILD_TARGET");
            environment.set(
                "CARGO_TARGET_DIR",
                crate::repository::CheckoutOps(&checkout)
                    .tools_root(environment)
                    .join(".vmux/standalone")
                    .as_os_str(),
            );
        }
        if (website_serve
            || (platform == Some("web")
                && !CliInvocationOps(invocation).is("dx.serve")
                && !CliInvocationOps(invocation).is("dx.bundle")
                && !CliInvocationOps(invocation).is("dx.release")
                && !CliInvocationOps(invocation).is("dx.checks.release")))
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
                        .insert(CliResult(Err(e.to_string())));
                    continue;
                }
            }
        }
        commands.entity(entity).insert(TargetConfigured);
    }
}

fn ensure_tooling(
    mut requests: Preparations<(
        With<TargetConfigured>,
        Without<ToolsPrepared>,
        Without<tooling::Waiting>,
    )>,
    prepared: Query<(), With<tooling::Checked>>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, mut settings) in &mut requests {
        let bypass_bootstrap = CliInvocationOps(invocation).is("dx.cache.clean")
            || CliInvocationOps(invocation).is("dx.cache.status")
            || CliInvocationOps(invocation).is("dx.stop")
            || CliInvocationOps(invocation).is("dx.reset-layout");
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
    mut requests: Preparations<(With<ToolsPrepared>, Without<SettingsConfigured>)>,
    mut commands: Commands,
) {
    for (entity, invocation, _, checkout, mut settings) in &mut requests {
        let environment = &mut settings.0;
        let website_serve = ServePlan::is_monorepo_website_serve(invocation, &checkout.root);
        let profile = if website_serve {
            Some("dev")
        } else if CliInvocationOps(invocation).is("dx.serve") {
            Some(if CliInvocationOps(invocation).flag("release") {
                "release"
            } else {
                "dev"
            })
        } else if CliInvocationOps(invocation).is("dx.bundle") {
            Some(if CliInvocationOps(invocation).flag("debug") {
                "dev"
            } else {
                "release"
            })
        } else if CliInvocationOps(invocation).is("dx.release")
            || CliInvocationOps(invocation).is("dx.checks.release")
        {
            Some("release")
        } else {
            CliInvocationOps(invocation).value("build-profile")
        };
        let platform = if website_serve {
            Some("web")
        } else {
            CliInvocationOps(invocation).value("platform")
        };
        if let Some(profile) = profile {
            environment.set("VMUX_BUILD_PROFILE", profile);
        } else if !environment.present("VMUX_BUILD_PROFILE") {
            environment.set("VMUX_BUILD_PROFILE", "dev");
        }
        if let Some(platform) = platform {
            environment.set("VMUX_DX_PLATFORM", platform);
        }
        if let Some(features) = CliInvocationOps(invocation).value_os("features") {
            environment.set("VMUX_DESKTOP_FEATURE_SET", features.to_owned());
        }
        if let Some(profile) = CliInvocationOps(invocation).value_os("profile") {
            environment.set("VMUX_PROFILE", profile);
        } else if !environment.present("VMUX_PROFILE") {
            environment.set("VMUX_PROFILE", "personal");
        }
        commands.entity(entity).insert(SettingsConfigured);
    }
}

fn accept(
    mut requests: Preparations<(
        With<SettingsConfigured>,
        Without<Accepted>,
        Without<Admitting>,
    )>,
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
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        if !validated
            .get(entity)
            .is_ok_and(|validated| validated.0 == checkout.target)
        {
            commands.entity(entity).insert((
                Admitting,
                Operation::bundle(&invocation.command).unwrap().running(),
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
                storage_runtime::Request::new(storage_runtime::RequestKind::Validate),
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
            Operation::bundle(&invocation.command).unwrap().running(),
            Name::new(invocation.command.clone()),
            CreatedAt::now(),
            Cwd(checkout.root.clone()),
            checkout.clone(),
            storage,
            Settings(environment),
        ));
    }
}
