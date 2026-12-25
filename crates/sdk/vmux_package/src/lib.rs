use bevy_app::{App, Plugin};

pub mod bundle;
mod cli_package;
mod dispatch;
mod package;
mod publication;
mod storage;
#[cfg(test)]
mod testing;
pub mod updates;
pub mod version_bump;

pub type Result<T> = vmux_dx::Result<T>;

pub struct PackageWorkflowPlugin;

impl Plugin for PackageWorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            updates::UpdatesPlugin,
            publication::PublicationPlugin,
            cli_package::CliPackagePlugin,
            package::PackagePlugin,
            version_bump::VersionBumpPlugin,
            dispatch::DispatchPlugin,
        ));
    }
}
