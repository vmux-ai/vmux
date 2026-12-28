use bevy_app::{App, Plugin};
use bevy_asset::AssetApp;

use crate::common::custom_scheme::asset_loader::{SchemeResponseAssetLoader, SchemeResponseHandle};
use crate::core::prelude::SchemeResponse;

pub mod asset_loader;
pub(crate) mod responser;

pub(crate) struct CustomSchemePlugin;

impl Plugin for CustomSchemePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<SchemeResponse>()
            .register_type::<SchemeResponseHandle>()
            .init_asset::<SchemeResponse>()
            .init_asset_loader::<SchemeResponseAssetLoader>()
            .add_plugins(responser::ResponserPlugin);
    }
}
