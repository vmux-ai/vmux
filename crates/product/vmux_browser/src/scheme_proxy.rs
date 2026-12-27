use std::sync::Arc;

use bevy_app::prelude::*;
use vmux_cef::prelude::CustomSchemeProxy;

use favicon::{FaviconProxyEnvelope, FaviconProxyPlugin, FaviconProxySender};
use map_tile::{MapTileProxyEnvelope, MapTileProxyPlugin, MapTileProxySender};

pub(crate) mod favicon;
pub(crate) mod map_tile;

pub(crate) struct SchemeProxyPlugin;

impl Plugin for SchemeProxyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FaviconProxyPlugin, MapTileProxyPlugin));
        let favicon = app.world().resource::<FaviconProxySender>().clone();
        let map_tile = app.world().resource::<MapTileProxySender>().clone();
        app.insert_resource(CustomSchemeProxy(Arc::new(move |url, responser| {
            FaviconProxyEnvelope::handle_cef(url, responser.clone(), &favicon)
                || MapTileProxyEnvelope::handle_cef(url, responser, &map_tile)
        })));
    }
}
