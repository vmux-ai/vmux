use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;

use super::lease;

mod locate;
mod scan;

pub(super) struct RecoveryPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RecoveryPhase {
    Scan,
    Locate,
    Finalize,
}

impl Plugin for RecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RecoverCheckouts>()
            .add_message::<CheckoutRecoveryComplete>()
            .configure_sets(
                Update,
                (
                    RecoveryPhase::Scan,
                    RecoveryPhase::Locate,
                    RecoveryPhase::Finalize,
                )
                    .chain()
                    .in_set(RecoverySet),
            )
            .add_plugins((scan::RecoveryScanPlugin, locate::RecoveryLocatePlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct RecoverySet;

#[derive(Message)]
pub struct RecoverCheckouts {
    pub operation: Entity,
    pub managed_root: PathBuf,
}

#[derive(Message)]
pub struct CheckoutRecoveryComplete {
    pub operation: Entity,
    pub imported: usize,
    pub unreadable: usize,
}

#[derive(Component)]
struct Recovery;
#[derive(Component)]
struct RepositoryDirectory;
#[derive(Component)]
struct JournalFile;
#[derive(Component)]
struct Pending;
#[derive(Component)]
struct NativeJob(Entity);
#[derive(Component)]
struct Unreadable(String);
#[derive(Component)]
struct Imported;
#[derive(Component)]
struct Located;

#[derive(Component, serde::Deserialize)]
struct Record {
    owner: uuid::Uuid,
    repository: PathBuf,
    common_dir: PathBuf,
    path: PathBuf,
    branch: String,
    delete_branch: bool,
    observed_identity: Option<lease::Identity>,
    creation_revision: Option<String>,
    #[serde(default)]
    durable: bool,
    #[serde(default)]
    custody: Option<PathBuf>,
    #[serde(default)]
    move_source: Option<PathBuf>,
    #[serde(default)]
    move_target: Option<PathBuf>,
    #[serde(default)]
    move_candidates: Option<Vec<PathBuf>>,
}

struct StartNativeIo<C>(Entity, Entity, C, bool);

impl<C: Component> Command for StartNativeIo<C> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.1).is_err() {
            return;
        }
        let task = world
            .spawn((
                Name::new("Managed checkout IO"),
                vmux_ecs::Active,
                OperationBundle::try_new("managed-checkout-io").expect("fixed checkout IO kind"),
                self.2,
                ChildOf(self.0),
            ))
            .id();
        if let Ok(mut entity) = world.get_entity_mut(self.1) {
            if self.3 {
                entity.insert((Pending, NativeJob(task)));
            } else {
                entity.insert(NativeJob(task));
            }
        }
    }
}
