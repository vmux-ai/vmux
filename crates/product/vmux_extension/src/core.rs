use std::collections::{BTreeMap, HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::extension::{
    ExtPinRequest, ExtRow, ExtStatus, ExtToggleRequest, ExtUninstallRequest, ExtensionsUiState,
};
use vmux_ecs::{OperationBundle, OperationTarget, Revision};
use vmux_store::AutoSavePlugin;

use crate::snapshot::{ExtEntry, ExtensionGrants, GrantsCovered, Index};

pub use model::*;
pub use model::{Changed, State};

mod model;
mod mutate;
mod mutate_install;
mod pipeline;
mod reconcile;
mod reconcile_prune;
mod resolve;
#[cfg(test)]
mod tests;

pub struct CorePlugin;

impl Plugin for CorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AutoSavePlugin::<CatalogStore>::default())
            .init_resource::<Clock>()
            .add_message::<LoadRequest>()
            .add_message::<LoadCompleted>()
            .add_message::<WriteTaskRequest>()
            .add_message::<WriteCompleted>()
            .add_message::<Changed>()
            .add_message::<CleanupRequest>()
            .add_message::<Reconcile>()
            .add_schedule(Schedule::new(ExtensionSchedule))
            .configure_sets(
                ExtensionSchedule,
                (ExtensionSet::Resolve, ExtensionSet::Accept).chain(),
            )
            .configure_sets(
                ExtensionSchedule,
                (
                    ResolvePhase::Prepare,
                    ResolvePhase::Complete,
                    ResolvePhase::Reconcile,
                    ResolvePhase::Evidence,
                    ResolvePhase::Snapshot,
                )
                    .chain()
                    .in_set(ExtensionSet::Resolve),
            )
            .add_plugins((
                resolve::ResolvePlugin,
                reconcile::ReconcilePlugin,
                pipeline::PipelinePlugin,
                mutate::MutatePlugin,
            ))
            .add_systems(
                ExtensionSchedule,
                (ApplyDeferred, sync_catalog_snapshot)
                    .chain()
                    .in_set(ResolvePhase::Snapshot),
            )
            .add_systems(Update, step.in_set(ExtensionSet::Step));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ResolvePhase {
    Prepare,
    Complete,
    Reconcile,
    Evidence,
    Snapshot,
}

#[derive(Component)]
struct Pending;

#[derive(Bundle)]
struct PendingParts {
    pending: Pending,
    scope: Scope,
    profile: ProfileId,
}

impl From<(Ticket, String)> for PendingParts {
    fn from((ticket, profile): (Ticket, String)) -> Self {
        Self {
            pending: Pending,
            scope: Scope(ticket),
            profile: ProfileId(profile),
        }
    }
}

#[derive(Bundle)]
struct PendingBundle {
    operation: OperationBundle,
    target: OperationTarget,
    parts: PendingParts,
}

impl From<(Ticket, String, &'static str)> for PendingBundle {
    fn from((ticket, profile, kind): (Ticket, String, &'static str)) -> Self {
        let owner = ticket.owner;
        Self {
            operation: OperationBundle::named(kind),
            target: OperationTarget::new(owner),
            parts: PendingParts::from((ticket, profile)),
        }
    }
}

#[derive(Component)]
pub struct Toggle {
    enabled: bool,
    approve_permissions: bool,
}

#[derive(Bundle)]
pub struct ToggleBundle {
    pending: PendingBundle,
    toggle: Toggle,
    id: Id,
}

impl From<(Ticket, String, ExtToggleRequest)> for ToggleBundle {
    fn from((ticket, profile, request): (Ticket, String, ExtToggleRequest)) -> Self {
        Self {
            pending: PendingBundle::from((ticket, profile, "extension.toggle")),
            toggle: Toggle {
                enabled: request.enabled,
                approve_permissions: request.approve_permissions,
            },
            id: Id(request.id),
        }
    }
}

#[derive(Component)]
pub struct Pin(bool);

#[derive(Bundle)]
pub struct PinBundle {
    pending: PendingBundle,
    pin: Pin,
    id: Id,
}

impl From<(Ticket, String, ExtPinRequest)> for PinBundle {
    fn from((ticket, profile, request): (Ticket, String, ExtPinRequest)) -> Self {
        Self {
            pending: PendingBundle::from((ticket, profile, "extension.pin")),
            pin: Pin(request.pinned),
            id: Id(request.id),
        }
    }
}

#[derive(Component)]
pub struct Uninstall;

#[derive(Bundle)]
pub struct UninstallBundle {
    pending: PendingBundle,
    uninstall: Uninstall,
    id: Id,
}

impl From<(Ticket, String, ExtUninstallRequest)> for UninstallBundle {
    fn from((ticket, profile, request): (Ticket, String, ExtUninstallRequest)) -> Self {
        Self {
            pending: PendingBundle::from((ticket, profile, "extension.remove")),
            uninstall: Uninstall,
            id: Id(request.id),
        }
    }
}

#[derive(Component)]
pub struct Grant;

#[derive(Bundle)]
pub struct GrantBundle {
    pending: PendingBundle,
    grant: Grant,
    id: Id,
    grants: Grants,
}

impl From<(Ticket, String, String, ExtensionGrants)> for GrantBundle {
    fn from((ticket, profile, id, grants): (Ticket, String, String, ExtensionGrants)) -> Self {
        Self {
            pending: PendingBundle::from((ticket, profile, "extension.grant")),
            grant: Grant,
            id: Id(id),
            grants: Grants(grants),
        }
    }
}

#[derive(Component)]
pub struct Save;

#[derive(Bundle)]
pub struct SaveBundle {
    pending: PendingBundle,
    save: Save,
}

impl From<Ticket> for SaveBundle {
    fn from(ticket: Ticket) -> Self {
        Self {
            pending: PendingBundle::from((ticket, String::new(), "extension.save")),
            save: Save,
        }
    }
}

#[derive(Component)]
pub struct Install;

#[derive(Bundle)]
pub struct PreparedInstallBundle {
    parts: PendingParts,
    install: Install,
    id: Id,
    name: Name,
    version: Version,
    popup: Popup,
    icon: Icon,
    permissions: Permissions,
    optional_permissions: OptionalPermissions,
    host_permissions: HostPermissions,
    optional_host_permissions: OptionalHostPermissions,
    source_hash: SourceHash,
    public_key: PublicKey,
}

impl From<(Ticket, String, ExtEntry)> for PreparedInstallBundle {
    fn from((ticket, profile, entry): (Ticket, String, ExtEntry)) -> Self {
        Self {
            parts: PendingParts::from((ticket, profile)),
            install: Install,
            id: Id(entry.id),
            name: Name::new(entry.name),
            version: Version(entry.version),
            popup: Popup(entry.popup),
            icon: Icon(entry.icon),
            permissions: Permissions(entry.permissions),
            optional_permissions: OptionalPermissions(entry.optional_permissions),
            host_permissions: HostPermissions(entry.host_permissions),
            optional_host_permissions: OptionalHostPermissions(entry.optional_host_permissions),
            source_hash: SourceHash(entry.source_hash),
            public_key: PublicKey(entry.public_key_b64),
        }
    }
}

#[derive(Bundle)]
pub struct InstallBundle {
    operation: OperationBundle,
    target: OperationTarget,
    prepared: PreparedInstallBundle,
}

impl From<(Ticket, String, ExtEntry)> for InstallBundle {
    fn from((ticket, profile, entry): (Ticket, String, ExtEntry)) -> Self {
        let owner = ticket.owner;
        Self {
            operation: OperationBundle::named("extension.install"),
            target: OperationTarget::new(owner),
            prepared: PreparedInstallBundle::from((ticket, profile, entry)),
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct CatalogSnapshot {
    pub index: Result<Index, String>,
    pub associations: HashMap<(String, String), Entity>,
}

impl Default for CatalogSnapshot {
    fn default() -> Self {
        Self {
            index: Err("extension store is not loaded".into()),
            associations: HashMap::new(),
        }
    }
}

pub struct ProjectedExtensionsUiState(pub ExtensionsUiState);

impl From<(&Index, &str, &[String])> for ProjectedExtensionsUiState {
    fn from((index, profile, loaded): (&Index, &str, &[String])) -> Self {
        let mut extensions = Vec::new();
        let mut enabled_ids = Vec::new();
        for entry in &index.entries {
            let enabled = entry.profile_enabled.get(profile).copied().unwrap_or(false);
            if enabled {
                enabled_ids.push(entry.id.clone());
            }
            if !entry.profile_enabled.contains_key(profile) {
                continue;
            }
            let grants = entry
                .approved_grants
                .get(profile)
                .cloned()
                .unwrap_or_default();
            extensions.push(ExtRow {
                id: entry.id.clone(),
                name: entry.name.clone(),
                version: entry.version.clone(),
                icon: entry.icon.clone(),
                popup: entry.popup.clone(),
                enabled,
                pinned: entry.profile_pinned.get(profile).copied().unwrap_or(false),
                needs_approval: !GrantsCovered::from((
                    &grants,
                    entry.permissions.as_slice(),
                    entry.host_permissions.as_slice(),
                ))
                .0,
                required_permissions: entry.permissions.clone(),
                required_host_permissions: entry.host_permissions.clone(),
                status: if enabled {
                    ExtStatus::Installed
                } else {
                    ExtStatus::Disabled
                },
            });
        }
        enabled_ids.sort();
        let mut loaded_ids = loaded.to_vec();
        loaded_ids.sort();
        let visible = extensions.clone();
        Self(ExtensionsUiState {
            loaded: true,
            extensions,
            visible,
            query: String::new(),
            installing: Vec::new(),
            pending: enabled_ids != loaded_ids,
        })
    }
}

fn sync_catalog_snapshot(
    roots: Query<(Entity, &Root, &Scope, Has<Loaded>)>,
    packages: Query<
        (
            Entity,
            &Id,
            &Name,
            &Version,
            &Popup,
            &Icon,
            &Permissions,
            &OptionalPermissions,
            &HostPermissions,
            &OptionalHostPermissions,
            &SourceHash,
            &PublicKey,
            &ChildOf,
        ),
        With<Package>,
    >,
    associations: Query<
        (
            Entity,
            &ProfileId,
            Has<Enabled>,
            Has<vmux_ecs::Pin>,
            &Grants,
            &ChildOf,
        ),
        (With<Association>, With<Installed>),
    >,
    mut commands: Commands,
) {
    for (owner, root, scope, loaded) in &roots {
        if root.0 != scope.0.directory || !loaded {
            commands.entity(owner).insert(CatalogSnapshot::default());
            continue;
        }
        let mut snapshot = Index::default();
        let mut ids = HashSet::new();
        let mut duplicate_error = None;
        let mut assoc_map: HashMap<(String, String), Option<Entity>> = HashMap::new();
        for (
            entity,
            id,
            name,
            version,
            popup,
            icon,
            permissions,
            optional_permissions,
            hosts,
            optional_hosts,
            hash,
            public_key,
            parent,
        ) in &packages
        {
            if parent.parent() != owner {
                continue;
            }
            if !ids.insert(id.0.clone()) {
                duplicate_error = Some("duplicate extension package identity".to_string());
                break;
            }
            let mut entry = ExtEntry {
                id: id.0.clone(),
                name: name.as_str().into(),
                version: version.0.clone(),
                popup: popup.0.clone(),
                icon: icon.0.clone(),
                enabled: false,
                profile_enabled: BTreeMap::new(),
                profile_pinned: BTreeMap::new(),
                permissions: permissions.0.clone(),
                optional_permissions: optional_permissions.0.clone(),
                host_permissions: hosts.0.clone(),
                optional_host_permissions: optional_hosts.0.clone(),
                approved_grants: BTreeMap::new(),
                source_hash: hash.0.clone(),
                public_key_b64: public_key.0.clone(),
            };
            for (assoc_entity, profile, enabled, pinned, grants, parent) in &associations {
                if parent.parent() != entity {
                    continue;
                }
                if entry
                    .profile_enabled
                    .insert(profile.0.clone(), enabled)
                    .is_some()
                {
                    duplicate_error = Some("duplicate extension profile association".to_string());
                    break;
                }
                assoc_map
                    .entry((id.0.clone(), profile.0.clone()))
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(assoc_entity));
                entry.profile_pinned.insert(profile.0.clone(), pinned);
                entry
                    .approved_grants
                    .insert(profile.0.clone(), grants.0.clone());
            }
            if duplicate_error.is_some() {
                break;
            }
            snapshot.entries.push(entry);
        }
        snapshot.entries.sort_by(|a, b| a.id.cmp(&b.id));
        let catalog_snapshot = match duplicate_error {
            Some(error) => CatalogSnapshot {
                index: Err(error),
                associations: HashMap::new(),
            },
            None => CatalogSnapshot {
                index: Ok(snapshot),
                associations: assoc_map
                    .into_iter()
                    .filter_map(|(key, val)| val.map(|entity| (key, entity)))
                    .collect(),
            },
        };
        commands.entity(owner).insert(catalog_snapshot);
    }
}

fn step(world: &mut World) {
    world.run_schedule(ExtensionSchedule);
}

#[derive(Resource, Default)]
struct Clock {
    generation: u64,
    order: u64,
}

#[derive(Component)]
struct Queued(u64);

#[derive(Component)]
struct RepairRequired;

#[derive(Component)]
struct RepairSuspended;

#[derive(Component)]
struct Writing {
    ticket: Ticket,
    operation: Entity,
    base: Revision,
    revision: u64,
    snapshot: Index,
    cleanup: Option<(String, String)>,
    before: State,
    managed: bool,
}

#[derive(Message)]
struct Reconcile {
    ticket: Ticket,
    snapshot: Index,
    revision: Revision,
}
