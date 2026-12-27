use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};

use crate::state::{
    ToolAdoptRequest, ToolForgetRequest, ToolInstallRequest, ToolOperationKey, ToolOperationKind,
    ToolProvider, ToolUninstallRequest, ToolUpdateRequest,
};
use crate::{
    ToolInventoryChanged, ToolOperationFailed, ToolOperationFinished, ToolOperationRouteSet,
    ToolOperationSpec, ToolProviderId, ToolProviderTarget, ToolStore, ToolStoreOperation,
    ToolStoreTarget, ToolTaskSet, ToolsManifest,
};

mod lifecycle;
mod run;
#[cfg(test)]
mod tests;

pub(crate) struct PackageChangePlugin;

impl Plugin for PackageChangePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((run::RunPlugin, lifecycle::LifecyclePlugin))
            .configure_sets(
                Update,
                (Stage::Retire, Stage::Run, Stage::Finish)
                    .chain()
                    .in_set(ToolTaskSet::Start),
            )
            .add_systems(
                Update,
                (
                    route::<ToolInstallRequest>,
                    route::<ToolUpdateRequest>,
                    route::<ToolUninstallRequest>,
                    route::<ToolAdoptRequest>,
                    route::<ToolForgetRequest>,
                )
                    .in_set(ToolOperationRouteSet),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Retire,
    Run,
    Finish,
}

#[derive(Component)]
struct Change {
    release_requester: bool,
    store: Entity,
    provider: Entity,
    id: ToolProvider,
    item: String,
    enabled: bool,
    message: String,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolPackageRequester(pub Entity);

#[derive(Component)]
struct Accepted<R: Send + Sync + 'static>(PhantomData<R>);

#[derive(Component)]
struct Process {
    program: String,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
    timeout: std::time::Duration,
}

#[derive(Component)]
struct Started;

#[derive(Component)]
struct Waiting {
    work: Entity,
}

#[derive(Component)]
struct Manifest(ToolsManifest);

#[derive(Component)]
struct Executing;

#[derive(Component)]
struct Ready;

#[derive(Component)]
struct Outcome(Result<(), String>);

#[derive(Component)]
pub struct Published;

#[derive(bevy_ecs::system::SystemParam)]
struct PackageCompletion<'w, 's> {
    changed: MessageWriter<'w, ToolInventoryChanged>,
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
    commands: Commands<'w, 's>,
}

fn route<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (
            Entity,
            &ToolOperationSpec<R>,
            &ToolStoreTarget,
            &ToolProviderTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (
            Added<ToolStoreTarget>,
            Without<Waiting>,
            Without<ToolOperationFinished>,
        ),
    >,
    stores: Query<&ToolStore>,
    providers: Query<&ToolProviderId, With<crate::observation::ManifestProvider>>,
    mut commands: Commands,
) where
    ToolOperationKey: From<R>,
{
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let key = ToolOperationKey::from(request.0.clone());
        let Ok(id) = providers.get(vmux_ecs::EntityTargetOps(*provider).entity()) else {
            continue;
        };
        let native = matches!(
            key.kind,
            ToolOperationKind::Install | ToolOperationKind::Update | ToolOperationKind::Uninstall
        );
        if key.provider != id.0
            || id.0.is("mcp")
            || (native && !matches!(id.0.id(), "npm" | "homebrew-formula" | "homebrew-cask"))
        {
            continue;
        }
        let Ok(captured) = stores.get(vmux_ecs::EntityTargetOps(*store).entity()) else {
            continue;
        };
        let item = key.item_id.trim();
        let invalid_brew = matches!(id.0.id(), "homebrew" | "homebrew-cask")
            && !crate::BrewPackageNames::is_valid(item);
        if item.is_empty()
            || invalid_brew
            || !id.0.is("mcp") && (item.starts_with('-') || item.contains('\0'))
        {
            commands.entity(entity).insert((
                ToolStoreOperation,
                ToolOperationFailed("package name is required".into()),
                ToolOperationFinished,
            ));
            continue;
        }
        if id.0.id() == "homebrew-cask"
            && item == "vmux"
            && key.kind == ToolOperationKind::Uninstall
        {
            commands.entity(entity).insert((
                ToolStoreOperation,
                ToolOperationFailed("the Vmux cask cannot be removed".into()),
                ToolOperationFinished,
            ));
            continue;
        }
        let enabled = matches!(
            key.kind,
            ToolOperationKind::Install | ToolOperationKind::Update | ToolOperationKind::Adopt
        );
        let message = match key.kind {
            ToolOperationKind::Install => format!("{item} installed"),
            ToolOperationKind::Update => format!("{item} updated"),
            ToolOperationKind::Uninstall => format!("{item} removed"),
            ToolOperationKind::Adopt => format!("{item} is now managed"),
            ToolOperationKind::Forget => format!("{item} removed from tools.ron"),
            _ => continue,
        };
        let work = commands
            .spawn((
                Name::new(format!("Change package {item}")),
                OperationBundle::named("tool.package.change"),
                OperationRetained,
                OperationTarget::new(vmux_ecs::EntityTargetOps(*store).entity()),
                captured.clone(),
                Accepted::<R>(PhantomData),
                ToolPackageRequester(entity),
                Change {
                    release_requester: !retained,
                    store: vmux_ecs::EntityTargetOps(*store).entity(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    id: id.0.clone(),
                    item: item.into(),
                    enabled,
                    message,
                },
            ))
            .id();
        if native {
            commands
                .entity(work)
                .insert(Process::new(&id.0, key.kind, item));
        }
        let mut requester = commands.entity(entity);
        requester
            .insert((ToolStoreOperation, Waiting { work }))
            .remove::<crate::ExternalToolOperation>();
        if !retained {
            requester.insert(OperationRetained);
        }
    }
}

impl Process {
    fn new(provider: &ToolProvider, kind: ToolOperationKind, item: &str) -> Self {
        let mut arguments = Vec::new();
        let program = if provider.id() == "npm" {
            "npm"
        } else {
            "brew"
        };
        let verb = match kind {
            ToolOperationKind::Install => "install",
            ToolOperationKind::Update if program == "brew" => "upgrade",
            ToolOperationKind::Update => "update",
            ToolOperationKind::Uninstall => "uninstall",
            _ => unreachable!(),
        };
        arguments.push(verb.into());
        if program == "npm" {
            arguments.push("--global".into());
        }
        if provider.id() == "homebrew-cask" {
            arguments.push("--cask".into());
        }
        arguments.push("--".into());
        arguments.push(item.into());
        Self {
            program: program.into(),
            arguments,
            environment: Vec::new(),
            timeout: std::time::Duration::from_secs(1200),
        }
    }
}
