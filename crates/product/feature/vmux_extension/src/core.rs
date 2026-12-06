use std::collections::{BTreeMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::extension::{ExtPinRequest, ExtToggleRequest, ExtUninstallRequest};
use vmux_ecs::store::AutoSavePlugin;
use vmux_ecs::{Operation, OperationPlugin, OperationTarget, Revision};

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
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<AutoSavePlugin<CatalogStore>>() {
            app.add_plugins(AutoSavePlugin::<CatalogStore>::default());
        }
        app.init_resource::<Clock>()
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

impl Pending {
    fn parts(ticket: Ticket, profile: String) -> impl Bundle {
        (Self, Scope(ticket), ProfileId(profile))
    }

    fn bundle(ticket: Ticket, profile: String, kind: &str) -> impl Bundle {
        (
            Operation::bundle(kind).unwrap(),
            OperationTarget::new(ticket.owner),
            Self::parts(ticket, profile),
        )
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
            Pending::bundle(ticket, profile, "extension.toggle"),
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
            Pending::bundle(ticket, profile, "extension.pin"),
            Self(request.pinned),
            Id(request.id),
        )
    }
}

#[derive(Component)]
pub struct Uninstall;

impl Uninstall {
    pub fn bundle(ticket: Ticket, profile: String, request: ExtUninstallRequest) -> impl Bundle {
        (
            Pending::bundle(ticket, profile, "extension.remove"),
            Self,
            Id(request.id),
        )
    }
}

#[derive(Component)]
pub struct Grant;

impl Grant {
    pub fn bundle(
        ticket: Ticket,
        profile: String,
        id: String,
        grants: ExtensionGrants,
    ) -> impl Bundle {
        (
            Pending::bundle(ticket, profile, "extension.grant"),
            Self,
            Id(id),
            Grants(grants),
        )
    }
}

#[derive(Component)]
pub struct Save;

impl Save {
    pub fn bundle(ticket: Ticket) -> impl Bundle {
        (
            Pending::bundle(ticket, String::new(), "extension.save"),
            Self,
        )
    }
}

#[derive(Component)]
pub struct Install;

impl Install {
    pub fn bundle(ticket: Ticket, profile: String, entry: ExtEntry) -> impl Bundle {
        (
            Operation::bundle("extension.install").unwrap(),
            OperationTarget::new(ticket.owner),
            Self::prepared(ticket, profile, entry),
        )
    }

    pub(crate) fn prepared(ticket: Ticket, profile: String, entry: ExtEntry) -> impl Bundle {
        (
            Pending::parts(ticket, profile),
            Self,
            Id(entry.id),
            Name::new(entry.name),
            Version(entry.version),
            Popup(entry.popup),
            Icon(entry.icon),
            Permissions(entry.permissions),
            OptionalPermissions(entry.optional_permissions),
            HostPermissions(entry.host_permissions),
            OptionalHostPermissions(entry.optional_host_permissions),
            SourceHash(entry.source_hash),
            PublicKey(entry.public_key_b64),
        )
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
            Has<Pinned>,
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

struct ClockTick<'a>(&'a mut Clock);

impl ClockTick<'_> {
    fn ticket(&mut self, owner: Entity, directory: &std::path::Path) -> Ticket {
        self.0.generation = self
            .0
            .generation
            .checked_add(1)
            .expect("extension generation exhausted");
        Ticket {
            owner,
            directory: directory.to_path_buf(),
            generation: self.0.generation,
        }
    }

    fn order(&mut self) -> u64 {
        self.0.order = self
            .0
            .order
            .checked_add(1)
            .expect("extension order exhausted");
        self.0.order
    }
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
