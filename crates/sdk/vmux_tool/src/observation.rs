use bevy_ecs::prelude::*;

pub use crate::catalog::{Detail, Icon, Id, Operations, Status, Version};
use crate::state::{OperationKind, Status as StateStatus};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObservationSet;

#[derive(Component)]
pub struct Handler;

#[derive(Component, Default)]
pub(crate) struct ManifestProvider;

#[derive(Component)]
#[require(ManifestProvider)]
pub struct PackageProvider;

#[derive(Component)]
pub struct Accepted;

#[derive(EntityEvent)]
pub struct ObserveProviderRequest {
    #[event_target]
    pub entity: Entity,
    pub observation: Entity,
    pub refresh_catalogs: bool,
}

#[derive(Component)]
pub struct Observation;

#[derive(Component)]
pub struct Finished {
    pub error: Option<String>,
}

#[derive(Component, Default)]
pub struct Diagnostics(pub Vec<String>);

#[derive(Component)]
pub struct Item;

#[derive(Component)]
pub struct Package;

#[derive(Component)]
pub struct Removable(pub bool);

#[derive(Component)]
pub struct Dotfile;

#[derive(Component)]
pub struct Discovered;

#[derive(Component)]
pub struct Managed;

#[derive(Bundle)]
pub struct ObservedTool {
    pub id: Id,
    pub name: Name,
    pub version: Version,
    pub icon: Icon,
    pub detail: Detail,
    pub status: Status,
    pub operations: Operations,
    pub item: Item,
}

impl ObservedTool {
    pub fn new(
        id: String,
        name: String,
        version: Option<String>,
        icon: Option<String>,
        detail: String,
        status: StateStatus,
        operations: Vec<OperationKind>,
    ) -> Self {
        Self {
            id: Id(id),
            name: Name::new(name),
            version: Version(version),
            icon: Icon(icon),
            detail: Detail(detail),
            status: Status(status),
            operations: Operations(operations),
            item: Item,
        }
    }
}

#[derive(Bundle)]
pub struct ObservedPackage {
    pub tool: ObservedTool,
    pub removable: Removable,
    pub package: Package,
}

impl ObservedPackage {
    pub fn new(tool: ObservedTool, removable: bool) -> Self {
        Self {
            tool,
            removable: Removable(removable),
            package: Package,
        }
    }
}

impl From<(StateStatus, bool, bool)> for Operations {
    fn from((status, managed, removable): (StateStatus, bool, bool)) -> Self {
        let mut operations = Vec::new();
        if !managed && matches!(status, StateStatus::Installed | StateStatus::Outdated) {
            operations.push(OperationKind::Adopt);
        }
        if status == StateStatus::Outdated {
            operations.push(OperationKind::Update);
        }
        if matches!(status, StateStatus::Available | StateStatus::Missing) {
            operations.push(OperationKind::Install);
        }
        if removable {
            operations.push(OperationKind::Uninstall);
        }
        Self(operations)
    }
}
