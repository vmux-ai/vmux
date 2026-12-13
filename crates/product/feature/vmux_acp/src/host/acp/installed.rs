use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_artifact::package_path::PackageName;
use vmux_artifact::store::{PackageStore, Receipt};
use vmux_ecs::profile::CurrentProfile;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};
use vmux_tool::ToolInventoryChanged;
use vmux_tool::io::ReadFile;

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
            .add_message::<ToolInventoryChanged>()
            .add_message::<InspectRequest>()
            .configure_sets(
                Update,
                (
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
                (invalidate, queue, lease, receipt)
                    .chain()
                    .in_set(InstalledPhase::Scan),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum InstalledPhase {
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
    profile: Entity,
    path: PathBuf,
    catalog: Entity,
    revision: u64,
}

impl Checked {
    pub(in crate::host) fn new(
        profile: Entity,
        path: PathBuf,
        catalog: Entity,
        revision: u64,
    ) -> Self {
        Self {
            profile,
            path,
            catalog,
            revision,
        }
    }
}

pub(in crate::host) struct CheckedOps<'a>(pub(in crate::host) &'a Checked);

impl CheckedOps<'_> {
    pub(in crate::host) fn profile_matches(
        &self,
        entity: Option<Entity>,
        paths: Option<&vmux_ecs::profile::ProfilePaths>,
    ) -> bool {
        entity == Some(self.0.profile) && paths.is_some_and(|paths| paths.agents() == self.0.path)
    }

    pub(super) fn scopes(&self, launch: &InstalledLaunch, name: &PackageName) -> Vec<PathBuf> {
        let mut scopes = vec![self.0.path.join("packages").join(name.as_str())];
        let runtime = if launch.npmrc.is_some() {
            Some("node")
        } else if launch.agent.path_prepend.is_some() {
            Some("uv")
        } else {
            None
        };
        if let Some(runtime) = runtime {
            let path = self.0.path.join("packages").join(runtime);
            if !scopes.contains(&path) {
                scopes.push(path);
            }
        }
        scopes
    }
}

#[derive(Component)]
struct Probe {
    scopes: Vec<PathBuf>,
}

#[derive(Component)]
struct Selected(RegistryAgent);

#[derive(Component)]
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
struct Ready(bool);
#[derive(Component)]
struct Finished;

#[derive(SystemParam)]
struct Context<'w, 's> {
    profile: CurrentProfile<'w, 's>,
    catalogs: Query<'w, 's, (Entity, &'static Catalog, &'static CatalogSource)>,
    policy: Query<'w, 's, &'static crate::policy::AcpRegistryPolicy>,
}

impl Context<'_, '_> {
    fn source(&self) -> Option<Checked> {
        let profile = self.profile.entity()?;
        let paths = self.profile.paths()?;
        let (catalog, state, source) = self.catalogs.single().ok()?;
        let policy = self.policy.single().ok()?;
        if !state.ready
            || source.profile != Some(profile)
            || source.cache != paths.agents().join("registry.json")
            || source.url != policy.url
        {
            return None;
        }
        Some(Checked::new(
            profile,
            paths.agents(),
            catalog,
            state.revision,
        ))
    }
}

fn invalidate(
    context: Context,
    definitions: Query<(Entity, Ref<RegistryAgent>, &ChildOf, Option<&Checked>)>,
    probes: Query<
        (
            Entity,
            &Checked,
            &Selected,
            Option<&OperationTarget>,
            &OperationState,
        ),
        With<Probe>,
    >,
    mut packages: MessageReader<AcpPackageChanged>,
    mut tools: MessageReader<ToolInventoryChanged>,
    mut inspections: MessageReader<InspectRequest>,
    mut commands: Commands,
) {
    let source = context.source();
    let mut changed = std::collections::BTreeSet::new();
    for package in packages.read() {
        changed.insert(package.agent_id.clone());
    }
    let mut refresh_all = false;
    for tool in tools.read() {
        refresh_all |= tool.0.is("acp");
    }
    for inspection in inspections.read() {
        let Some(source) = &source else {
            continue;
        };
        if inspection.agents != source.path {
            continue;
        }
        changed.insert(inspection.id.clone());
        for (_, agent, _, _) in &definitions {
            let runtime = match crate::host::acp::registry_target::RegistryAgentOps(&agent)
                .preferred_runtime()
            {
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
    for (entity, agent, parent, checked) in &definitions {
        if checked.is_some()
            && (refresh_all
                || changed.contains(&agent.id)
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
    for (entity, probe_source, selected, target, state) in &probes {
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
        if refresh_all
            || changed.contains(&selected.0.id)
            || source.as_ref() != Some(probe_source)
            || !valid
        {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn queue(
    context: Context,
    definitions: Query<(Entity, &RegistryAgent, &ChildOf), Without<Checked>>,
    probes: Query<&OperationTarget, With<Probe>>,
    mut commands: Commands,
) {
    let Some(source) = context.source() else {
        return;
    };
    let store = PackageStore::at(source.path.clone());
    for (entity, agent, parent) in &definitions {
        if parent.parent() != source.catalog
            || probes.iter().any(|target| target.entity() == entity)
        {
            continue;
        }
        let Ok(name) = PackageName::parse(&agent.id) else {
            commands.entity(entity).insert(source.clone());
            continue;
        };
        let mut scopes = vec![store.package_dir(&name)];
        let runtime =
            match crate::host::acp::registry_target::RegistryAgentOps(agent).preferred_runtime() {
                Runtime::None => None,
                Runtime::Node => Some("node"),
                Runtime::Uv => Some("uv"),
            };
        if let Some(runtime) = runtime {
            let path = store.package_dir(&PackageName::parse(runtime).unwrap());
            if !scopes.contains(&path) {
                scopes.push(path);
            }
        }
        commands.spawn((
            Name::new(format!("Observe installed ACP {}", agent.id)),
            Operation::bundle("acp.installed").unwrap(),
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
        let store = PackageStore::at(probe_source.path.clone());
        let Ok(name) = PackageName::parse(&agent.id) else {
            commands.entity(entity).insert(Finished);
            continue;
        };
        commands.entity(entity).insert((
            Lease(probe.scopes.clone()),
            OperationState::Running,
            Reading,
            JobRequest(ReadFile {
                path: store.package_dir(&name).join("vmux-receipt.json"),
                limit: 1024 * 1024,
            }),
        ));
    }
}

fn receipt(
    probes: Query<(Entity, &Selected, &OperationState, &JobResult<ReadFile>), With<Reading>>,
    mut commands: Commands,
) {
    for (entity, selected, state, result) in &probes {
        let agent = &selected.0;
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Reading, JobResult<ReadFile>)>();
        let receipt = match &result.0 {
            Ok(Ok(bytes)) => bytes
                .0
                .as_ref()
                .and_then(|bytes| serde_json::from_slice::<Receipt>(bytes).ok()),
            _ => None,
        };
        match receipt {
            Some(receipt) if receipt.name.as_str() == agent.id => {
                let mut entity = commands.entity(entity);
                entity.insert(receipt);
                match crate::host::acp::registry_target::RegistryAgentOps(agent).preferred_runtime()
                {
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
