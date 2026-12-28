use bevy_app::{App, Plugin};
use bevy_asset::AssetApp;

use crate::common::custom_scheme::asset_loader::{CefResponseAssetLoader, CefResponseHandle};
use crate::core::prelude::CefResponse;

pub mod asset_loader;
pub(crate) mod responser;

pub(crate) struct CustomSchemePlugin;

impl Plugin for CustomSchemePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<CefResponse>()
            .register_type::<CefResponseHandle>()
            .init_asset::<CefResponse>()
            .init_asset_loader::<CefResponseAssetLoader>()
            .add_plugins(responser::ResponserPlugin);
    }
}
