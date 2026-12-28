use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

pub use package::{
    Link, LinkOutcome, Remove, RemoveOutcome, Unlink, UnlinkOutcome, WriteReceipt,
    WriteReceiptOutcome,
};
pub use stage::{
    Download, DownloadOutcome, Extract, ExtractOutcome, MakeExecutable, MakeExecutableOutcome,
    Prepare, PrepareOutcome, Transferred,
};

mod package;
mod stage;

#[derive(Resource)]
struct RegisteredInstallIo;

pub struct InstallIoPlugin;

impl Plugin for InstallIoPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredInstallIo>() {
            return;
        }
        app.insert_resource(RegisteredInstallIo)
            .add_plugins((stage::StageIoPlugin, package::PackageIoPlugin));
    }

    fn is_unique(&self) -> bool {
        false
    }
}
