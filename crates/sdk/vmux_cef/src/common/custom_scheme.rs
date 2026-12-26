use bevy_app::{App, Plugin};

use crate::common::custom_scheme::asset_loader::LocalSchemeAssetLoaderPlugin;

pub mod asset_loader;
pub(crate) mod responser;

pub(crate) struct CustomSchemePlugin;

impl Plugin for CustomSchemePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((responser::ResponserPlugin, LocalSchemeAssetLoaderPlugin));
    }
}
