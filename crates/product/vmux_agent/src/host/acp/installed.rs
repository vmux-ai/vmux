use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::WorkerTaskFailed;
use vmux_os::installer::package_path::PackageName;
use vmux_os::installer::store::{PackageDir, PackageStore, Receipt};
use vmux_profile::ActiveProfileQuery;
use vmux_tool::InventoryChanged;
use vmux_tool::io::{ReadFile, ReadFileOutcome};

use super::AcpPackageChanged;
use super::installer::ResolvedAgent;
use super::package::{InspectRequest, Lease};
use super::registry::{Catalog, CatalogSource, RegistryAgent, Runtime};

mod finalize;
mod resolve;

pub(super) struct InstalledPlugin;

impl Plugin for InstalledPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((resolve::ResolvePlugin, finalize::FinalizePlugin))
            .add_message::<AcpPackageChanged>()
            .add_message::<InventoryChanged>()
            .add_message::<InspectRequest>()
            .configure_sets(
                Update,
                (
                    InstalledPhase::Invalidate,
                    InstalledPhase::Scan,
                    InstalledPhase::Resolve,
                    InstalledPhase::Finalize,
                )
                    .chain()
                    .in_set(InstalledSet)
                    .after(super::package::PreparationSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(
                Update,
                (invalidate_packages, invalidate_stale)
                    .chain()
                    .in_set(InstalledPhase::Invalidate),
            )
            .add_systems(
                Update,
                (queue, lease, receipt).chain().in_set(InstalledPhase::Scan),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum InstalledPhase {
    Invalidate,
    Scan,
    Resolve,
    Finalize,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::host) struct InstalledSet;

#[derive(Component)]
pub(in crate::host) struct InstalledAgent;

#[derive(Component, Clone)]
pub(in crate::host) struct InstalledLaunch {
    pub(super) agent: ResolvedAgent,
    pub(in crate::host) npmrc: Option<PathBuf>,
}

#[derive(Component, Clone, PartialEq, Eq)]
pub(in crate::host) struct Checked {
    pub(in crate::host) profile: Entity,
    pub(in crate::host) path: PathBuf,
    catalog: Entity,
    revision: u64,
}

impl From<(Entity, PathBuf, Entity, u64)> for Checked {
    fn from((profile, path, catalog, revision): (Entity, PathBuf, Entity, u64)) -> Self {
        Self {
            profile,
            path,
            catalog,
            revision,
        }
    }
}

#[derive(Component)]
struct Probe {
    scopes: Vec<PathBuf>,
}

#[derive(Component)]
struct Selected(RegistryAgent);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Reading;
#[derive(Component)]
struct Binary;
#[derive(Component)]
struct Node;
#[derive(Component)]
struct Uv;
#[derive(Component)]
struct File;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Ready(bool);
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Finished;

impl
    TryFrom<(
        Entity,
        &vmux_profile::Paths,
        (Entity, &Catalog, &CatalogSource),
        &crate::policy::AcpRegistryPolicy,
    )> for Checked
{
    type Error = ();

    fn try_from(
        (profile, paths, (catalog, state, source), policy): (
            Entity,
            &vmux_profile::Paths,
            (Entity, &Catalog, &CatalogSource),
            &crate::policy::AcpRegistryPolicy,
        ),
    ) -> Result<Self, Self::Error> {
        if !state.ready
            || source.profile != Some(profile)
            || source.cache != paths.data.join("agents").join("registry.json")
            || source.url != policy.url
        {
            return Err(());
        }
        Ok(Self::from((
            profile,
            paths.data.join("agents"),
            catalog,
            state.revision,
        )))
    }
}

fn invalidate_packages(
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    definitions: Query<(Entity, &RegistryAgent, Has<Checked>)>,
    probes: Query<(Entity, &Selected, &OperationState), With<Probe>>,
    mut packages: MessageReader<AcpPackageChanged>,
    mut inspections: MessageReader<InspectRequest>,
    mut commands: Commands,
) {
    let source = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policy.single().ok())
        .and_then(|((current, catalog), policy)| {
            Checked::try_from((current.entity, &current.directories.0, catalog, policy)).ok()
        });
    let mut changed = BTreeSet::new();
    for package in packages.read() {
        changed.insert(package.agent_id.clone());
    }
    for inspection in inspections.read() {
        let Some(source) = &source else {
            continue;
        };
        if inspection.agents != source.path {
            continue;
        }
        changed.insert(inspection.id.clone());
        for (_, agent, _) in &definitions {
            let runtime = match Runtime::from(&agent.distribution) {
                Runtime::None => None,
                Runtime::Node => Some("node"),
                Runtime::Uv => Some("uv"),
            };
            if let Some(runtime) = runtime
                && inspection
                    .scopes
                    .contains(&source.path.join("packages").join(runtime))
            {
                changed.insert(agent.id.clone());
            }
        }
    }
    if changed.is_empty() {
        return;
    }
    for (entity, agent, checked) in &definitions {
        if checked && changed.contains(&agent.id) {
            commands
                .entity(entity)
                .remove::<(Checked, InstalledAgent, InstalledLaunch, Receipt)>();
        }
    }
    for (entity, selected, state) in &probes {
        if matches!(state, OperationState::Pending | OperationState::Running)
            && changed.contains(&selected.0.id)
        {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn invalidate_stale(
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    definitions: Query<(Entity, Ref<RegistryAgent>, &ChildOf, Option<&Checked>)>,
    probes: Query<(Entity, &Checked, Option<&OperationTarget>, &OperationState), With<Probe>>,
    mut tools: MessageReader<InventoryChanged>,
    mut commands: Commands,
) {
    let source = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policy.single().ok())
        .and_then(|((current, catalog), policy)| {
            Checked::try_from((current.entity, &current.directories.0, catalog, policy)).ok()
        });
    let mut refresh_all = false;
    for tool in tools.read() {
        refresh_all |= tool.0.0 == "acp";
    }
    for (entity, agent, parent, checked) in &definitions {
        if checked.is_some()
            && (refresh_all
                || agent.is_changed()
                || source.as_ref() != checked
                || source
                    .as_ref()
                    .is_none_or(|source| parent.parent() != source.catalog))
        {
            commands
                .entity(entity)
                .remove::<(Checked, InstalledAgent, InstalledLaunch, Receipt)>();
        }
    }
    for (entity, probe_source, target, state) in &probes {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let valid = target.is_some_and(|target| {
            definitions
                .get(target.entity())
                .is_ok_and(|(_, agent, parent, _)| {
                    !agent.is_changed() && parent.parent() == probe_source.catalog
                })
        });
        if refresh_all || source.as_ref() != Some(probe_source) || !valid {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn queue(
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    definitions: Query<(Entity, &RegistryAgent, &ChildOf), Without<Checked>>,
    probes: Query<&OperationTarget, With<Probe>>,
    mut commands: Commands,
) {
    let Some(source) = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policy.single().ok())
        .and_then(|((current, catalog), policy)| {
            Checked::try_from((current.entity, &current.directories.0, catalog, policy)).ok()
        })
    else {
        return;
    };
    let store = PackageStore::from(source.path.clone());
    for (entity, agent, parent) in &definitions {
        if parent.parent() != source.catalog
            || probes.iter().any(|target| target.entity() == entity)
        {
            continue;
        }
        let Ok(name) = PackageName::try_from(agent.id.as_str()) else {
            commands.entity(entity).insert(source.clone());
            continue;
        };
        let mut scopes = vec![PackageDir::from((&store, &name)).0];
        let runtime = match Runtime::from(&agent.distribution) {
            Runtime::None => None,
            Runtime::Node => Some("node"),
            Runtime::Uv => Some("uv"),
        };
        if let Some(runtime) = runtime
            && let Ok(runtime_name) = PackageName::try_from(runtime)
        {
            let path = PackageDir::from((&store, &runtime_name)).0;
            if !scopes.contains(&path) {
                scopes.push(path);
            }
        }
        commands.spawn((
            Name::new(format!("Observe installed ACP {}", agent.id)),
            OperationBundle::named("acp.installed"),
            OperationRetained,
            OperationTarget::new(entity),
            Selected(agent.clone()),
            source.clone(),
            Probe { scopes },
        ));
    }
}

fn lease(
    probes: Query<
        (Entity, &Probe, &Checked, &Selected, &OperationState),
        (Without<Lease>, Without<Finished>),
    >,
    leases: Query<&Lease>,
    mut commands: Commands,
) {
    let mut occupied = Vec::new();
    for lease in &leases {
        occupied.extend(lease.0.iter().cloned());
    }
    for (entity, probe, probe_source, selected, state) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Pending
            || probe.scopes.iter().any(|path| occupied.contains(path))
        {
            continue;
        }
        occupied.extend(probe.scopes.iter().cloned());
        let store = PackageStore::from(probe_source.path.clone());
        let Ok(name) = PackageName::try_from(agent.id.as_str()) else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        commands.entity(entity).insert((
            Lease(probe.scopes.clone()),
            OperationState::Running,
            Reading,
            ReadFile {
                path: PackageDir::from((&store, &name))
                    .0
                    .join("vmux-receipt.json"),
                limit: 1024 * 1024,
            },
        ));
    }
}

fn receipt(
    probes: Populated<
        (
            Entity,
            &Selected,
            &OperationState,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        (
            With<Reading>,
            Or<(
                With<ReadFileOutcome>,
                With<WorkerTaskFailed<ReadFileOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, selected, state, outcome, _failed) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Reading, ReadFileOutcome, WorkerTaskFailed<ReadFileOutcome>)>();
        let receipt = match outcome {
            Some(ReadFileOutcome(Ok(bytes))) => bytes
                .0
                .as_ref()
                .and_then(|bytes| serde_json::from_slice::<Receipt>(bytes).ok()),
            _ => None,
        };
        match receipt {
            Some(receipt) if receipt.name.as_ref() == agent.id => {
                let mut entity = commands.entity(entity);
                entity.insert(receipt);
                match Runtime::from(&agent.distribution) {
                    Runtime::None => {
                        entity.insert(Binary);
                    }
                    Runtime::Node => {
                        entity.insert(Node);
                    }
                    Runtime::Uv => {
                        entity.insert(Uv);
                    }
                }
            }
            _ => {
                commands.entity(entity).insert(Finished);
            }
        }
    }
}

#[cfg(test)]
mod tests;
