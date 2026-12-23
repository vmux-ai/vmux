use std::sync::Arc;

use bevy::prelude::*;
use bevy_cef::core::prelude::Responser;
use bevy_cef::prelude::CustomSchemeProxy;

use favicon::{FaviconProxyPlugin, FaviconProxyRequest, FaviconProxySender};
use map_tile::{MapTileProxyPlugin, MapTileProxySender, MapTileRequest};

pub(crate) mod favicon;
pub(crate) mod map_tile;

pub(crate) trait SchemeProxy: Sized {
    type Sender;

    fn parse(request_url: &str) -> Result<Option<Self>, &'static str>;

    fn enqueue(self, sender: &Self::Sender, responser: Responser);

    fn handle_cef(url: &str, responser: Responser, sender: &Self::Sender) -> bool;
}

pub(crate) struct SchemeProxyPlugin;

impl Plugin for SchemeProxyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FaviconProxyPlugin, MapTileProxyPlugin));
        let favicon = app.world().resource::<FaviconProxySender>().clone();
        let map_tile = app.world().resource::<MapTileProxySender>().clone();
        app.insert_resource(CustomSchemeProxy(Arc::new(move |url, responser| {
            FaviconProxyRequest::handle_cef(url, responser.clone(), &favicon)
                || MapTileRequest::handle_cef(url, responser, &map_tile)
        })));
    }
}
