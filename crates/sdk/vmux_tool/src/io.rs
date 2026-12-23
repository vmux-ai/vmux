use bevy_app::{App, Plugin, Update};
use bevy_ecs::schedule::IntoScheduleConfigs;
use vmux_job::{JobPlugin, JobSet};

pub use crate::process::Execute;
pub use crate::storage::LocalFs;
pub use files::{
    BytesCopied, CopyFile, CreateDirectory, DirectoryCreated, FileIdentity, FileIdentityError,
    MovePath, ObservePath, PathFacts,
};
pub use fs::{
    DirectoryEntries, DirectoryEntry, ExecutableFacts, FileBytes, FindExecutable, InspectLink,
    LinkFacts, ReadDirectory, ReadFile, WriteFile,
};
pub use links::{CleanupPath, LinkPath, PathChanged, PathReceipt, PathReceiptOps, UnlinkPath};

mod files;
mod fs;
mod links;

pub struct ObservationIoPlugin;

impl Plugin for ObservationIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<ReadFile>::default(),
            JobPlugin::<ReadDirectory>::default(),
            JobPlugin::<WriteFile>::default(),
            JobPlugin::<Execute>::default(),
            JobPlugin::<InspectLink>::default(),
            JobPlugin::<FindExecutable>::default(),
            JobPlugin::<LinkPath>::default(),
            JobPlugin::<UnlinkPath>::default(),
            JobPlugin::<ObservePath>::default(),
            JobPlugin::<MovePath>::default(),
            JobPlugin::<CopyFile>::default(),
            JobPlugin::<CreateDirectory>::default(),
            JobPlugin::<CleanupPath>::default(),
        ))
        .configure_sets(
            Update,
            (
                vmux_ecs::ToolOperationSet::Observe.in_set(crate::ToolTaskSet::Start),
                crate::observation::ObservationSet.in_set(vmux_ecs::ToolOperationSet::Observe),
            ),
        )
        .configure_sets(Update, JobSet::Submit.after(crate::ToolTaskSet::Start));
    }
}
