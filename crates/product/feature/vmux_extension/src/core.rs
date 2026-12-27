use std::collections::{BTreeMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::extension::{ExtPinRequest, ExtToggleRequest, ExtUninstallRequest};
use vmux_ecs::{OperationBundle, OperationTarget, Revision};
use vmux_store::AutoSavePlugin;

use crate::snapshot::{ExtEntry, ExtensionGrants, Index};

pub use model::*;
pub use model::{Changed, State};

mod model;
mod mutate;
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
            .add_plugins((
                resolve::ResolvePlugin,
                pipeline::PipelinePlugin,
                mutate::MutatePlugin,
            ))
            .add_systems(Update, step.in_set(ExtensionSet::Step));
    }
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
            operation: OperationBundle::try_new(kind).unwrap(),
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

impl Toggle {
    pub fn bundle(ticket: Ticket, profile: String, request: ExtToggleRequest) -> impl Bundle {
        (
            PendingBundle::from((ticket, profile, "extension.toggle")),
            Self {
                enabled: request.enabled,
                approve_permissions: request.approve_permissions,
            },
            Id(request.id),
        )
    }
}

#[derive(Component)]
pub struct Pin(bool);

impl Pin {
    pub fn bundle(ticket: Ticket, profile: String, request: ExtPinRequest) -> impl Bundle {
        (
            PendingBundle::from((ticket, profile, "extension.pin")),
            Self(request.pinned),
            Id(request.id),
        )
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
            operation: OperationBundle::try_new("extension.install").unwrap(),
            target: OperationTarget::new(owner),
            prepared: PreparedInstallBundle::from((ticket, profile, entry)),
        }
    }
}

#[derive(SystemParam)]
pub struct Catalog<'w, 's> {
    roots: Query<
        'w,
        's,
        (
            &'static Root,
            &'static Scope,
            &'static Revision,
            Option<&'static Loaded>,
        ),
    >,
    packages: Query<
        'w,
        's,
        (
            Entity,
            &'static Id,
            &'static Name,
            &'static Version,
            &'static Popup,
            &'static Icon,
            &'static Permissions,
            &'static OptionalPermissions,
            &'static HostPermissions,
            &'static OptionalHostPermissions,
            &'static SourceHash,
            &'static PublicKey,
            &'static ChildOf,
        ),
        With<Package>,
    >,
    associations: Query<
        'w,
        's,
        (
            Entity,
            &'static ProfileId,
            Has<Enabled>,
            Has<vmux_ecs::Pin>,
            &'static Grants,
            &'static ChildOf,
        ),
        (With<Association>, With<Installed>),
    >,
}

impl Catalog<'_, '_> {
    pub fn association(&self, owner: Entity, id: &str, profile: &str) -> Option<Entity> {
        let ticket = self.ticket(owner)?;
        if !self.ready(ticket) {
            return None;
        }
        let mut package = None;
        for (entity, package_id, .., parent) in &self.packages {
            if parent.parent() == owner && package_id.0 == id {
                if package.is_some() {
                    return None;
                }
                package = Some(entity);
            }
        }
        let package = package?;
        let mut association = None;
        for (entity, profile_id, .., parent) in &self.associations {
            if parent.parent() == package && profile_id.0 == profile {
                if association.is_some() {
                    return None;
                }
                association = Some(entity);
            }
        }
        association
    }

    pub fn ticket(&self, owner: Entity) -> Option<&Ticket> {
        let (root, scope, _, _) = self.roots.get(owner).ok()?;
        if root.0 != scope.0.directory {
            return None;
        }
        Some(&scope.0)
    }

    pub fn ready(&self, ticket: &Ticket) -> bool {
        self.roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope, _, loaded)| {
                root.0 == ticket.directory && scope.0 == *ticket && loaded.is_some()
            })
    }

    pub fn revision(&self, owner: Entity) -> Option<Revision> {
        self.roots
            .get(owner)
            .ok()
            .map(|(_, _, revision, _)| *revision)
    }

    pub fn snapshot(&self, owner: Entity) -> Result<Index, String> {
        let ticket = self.ticket(owner).ok_or("extension root not found")?;
        if !self.ready(ticket) {
            return Err("extension store is not loaded".into());
        }
        let mut snapshot = Index::default();
        let mut ids = HashSet::new();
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
        ) in &self.packages
        {
            if parent.parent() != owner {
                continue;
            }
            if !ids.insert(id.0.clone()) {
                return Err("duplicate extension package identity".into());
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
            for (_, profile, enabled, pinned, grants, parent) in &self.associations {
                if parent.parent() != entity {
                    continue;
                }
                if entry
                    .profile_enabled
                    .insert(profile.0.clone(), enabled)
                    .is_some()
                {
                    return Err("duplicate extension profile association".into());
                }
                entry.profile_pinned.insert(profile.0.clone(), pinned);
                entry
                    .approved_grants
                    .insert(profile.0.clone(), grants.0.clone());
            }
            snapshot.entries.push(entry);
        }
        snapshot.entries.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(snapshot)
    }

    pub fn project_ui_state(
        index: &Index,
        profile: &str,
        loaded: &[String],
    ) -> vmux_api::extension::ExtensionsUiState {
        let mut extensions = Vec::new();
        let mut enabled_ids = Vec::new();
        for entry in &index.entries {
            if entry.enabled_for(profile) {
                enabled_ids.push(entry.id.clone());
            }
            if !entry.installed_for(profile) {
                continue;
            }
            let enabled = entry.enabled_for(profile);
            extensions.push(vmux_api::extension::ExtRow {
                id: entry.id.clone(),
                name: entry.name.clone(),
                version: entry.version.clone(),
                icon: entry.icon.clone(),
                popup: entry.popup.clone(),
                enabled,
                pinned: entry.pinned_for(profile),
                needs_approval: !entry
                    .grants_for(profile)
                    .covers(&entry.permissions, &entry.host_permissions),
                required_permissions: entry.permissions.clone(),
                required_host_permissions: entry.host_permissions.clone(),
                status: if enabled {
                    vmux_api::extension::ExtStatus::Installed
                } else {
                    vmux_api::extension::ExtStatus::Disabled
                },
            });
        }
        enabled_ids.sort();
        let mut loaded_ids = loaded.to_vec();
        loaded_ids.sort();
        let visible = extensions.clone();
        vmux_api::extension::ExtensionsUiState {
            loaded: true,
            extensions,
            visible,
            query: String::new(),
            installing: Vec::new(),
            pending: enabled_ids != loaded_ids,
        }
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
