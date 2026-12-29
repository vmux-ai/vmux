use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};

use crate::state::{
    AdoptRequest, ForgetRequest, InstallRequest, OperationKey, OperationKind, Provider,
    UninstallRequest, UpdateRequest,
};
use crate::{
    InventoryChanged, OperationFailed, OperationFinished, OperationSpec, ProviderId, Store,
    StoreOperation, ToolOperationRouteSet, ToolProviderTarget, ToolStoreTarget, ToolTaskSet,
    ToolsManifest,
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
                    route::<InstallRequest>,
                    route::<UpdateRequest>,
                    route::<UninstallRequest>,
                    route::<AdoptRequest>,
                    route::<ForgetRequest>,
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
    id: Provider,
    item: String,
    enabled: bool,
    message: String,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageRequester(pub Entity);

#[derive(Component)]
struct Accepted<R: Send + Sync + 'static>(PhantomData<R>);

#[derive(Component)]
struct Process {
    program: String,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
    timeout: Duration,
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
    changed: MessageWriter<'w, InventoryChanged>,
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
    commands: Commands<'w, 's>,
}

fn route<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (
            Entity,
            &OperationSpec<R>,
            &ToolStoreTarget,
            &ToolProviderTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (
            Added<ToolStoreTarget>,
            Without<Waiting>,
            Without<OperationFinished>,
        ),
    >,
    stores: Query<&Store>,
    providers: Query<&ProviderId, With<crate::observation::ManifestProvider>>,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let key = OperationKey::from(request.0.clone());
        let Ok(id) = providers.get(vmux_ecs::EntityTargetOps(*provider).entity()) else {
            continue;
        };
        let native = matches!(
            key.kind,
            OperationKind::Install | OperationKind::Update | OperationKind::Uninstall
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
            && (item.contains("..")
                || !item.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
                }));
        if item.is_empty()
            || invalid_brew
            || !id.0.is("mcp") && (item.starts_with('-') || item.contains('\0'))
        {
            commands.entity(entity).insert((
                StoreOperation,
                OperationFailed("package name is required".into()),
                OperationFinished,
            ));
            continue;
        }
        if id.0.id() == "homebrew-cask" && item == "vmux" && key.kind == OperationKind::Uninstall {
            commands.entity(entity).insert((
                StoreOperation,
                OperationFailed("the Vmux cask cannot be removed".into()),
                OperationFinished,
            ));
            continue;
        }
        let enabled = matches!(
            key.kind,
            OperationKind::Install | OperationKind::Update | OperationKind::Adopt
        );
        let message = match key.kind {
            OperationKind::Install => format!("{item} installed"),
            OperationKind::Update => format!("{item} updated"),
            OperationKind::Uninstall => format!("{item} removed"),
            OperationKind::Adopt => format!("{item} is now managed"),
            OperationKind::Forget => format!("{item} removed from tools.ron"),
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
                PackageRequester(entity),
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
                .insert(Process::from((&id.0, key.kind, item)));
        }
        let mut requester = commands.entity(entity);
        requester
            .insert((StoreOperation, Waiting { work }))
            .remove::<crate::ExternalToolOperation>();
        if !retained {
            requester.insert(OperationRetained);
        }
    }
}

impl From<(&Provider, OperationKind, &str)> for Process {
    fn from((provider, kind, item): (&Provider, OperationKind, &str)) -> Self {
        let mut arguments = Vec::new();
        let program = if provider.id() == "npm" {
            "npm"
        } else {
            "brew"
        };
        let verb = match kind {
            OperationKind::Install => "install",
            OperationKind::Update if program == "brew" => "upgrade",
            OperationKind::Update => "update",
            OperationKind::Uninstall => "uninstall",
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
            timeout: Duration::from_secs(1200),
        }
    }
}
