use std::sync::Arc;

use bevy_app::prelude::*;
use vmux_cef::core::prelude::SchemeResponse;
use vmux_cef::prelude::CustomSchemeProxy;

use favicon::{FaviconProxyEnvelope, FaviconProxyPlugin, FaviconProxyRequest, FaviconProxySender};
use map_tile::{
    MapTileProxyEnvelope, MapTileProxyPlugin, MapTileProxySender, MapTileRequest, TRANSPARENT_PNG,
};

pub(crate) mod favicon;
pub(crate) mod map_tile;

pub(crate) struct SchemeProxyPlugin;

impl Plugin for SchemeProxyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FaviconProxyPlugin, MapTileProxyPlugin));
        let favicon = app.world().resource::<FaviconProxySender>().clone();
        let map_tile = app.world().resource::<MapTileProxySender>().clone();
        app.insert_resource(CustomSchemeProxy(Arc::new(move |url, responser| {
            match FaviconProxyRequest::try_from(url) {
                Ok(request) => {
                    if let Err(error) = favicon.0.send(FaviconProxyEnvelope { request, responser })
                    {
                        let _ = error.into_inner().responser.0.send(SchemeResponse {
                            mime_type: "text/plain".to_string(),
                            status_code: 404,
                            data: Vec::new(),
                        });
                    }
                    return true;
                }
                Err(Some(error)) => {
                    bevy_log::error!("favicon proxy asset rejected url={url}: {error}");
                    let _ = responser.0.send(SchemeResponse {
                        mime_type: "text/plain".to_string(),
                        status_code: 400,
                        data: error.as_bytes().to_vec(),
                    });
                    return true;
                }
                Err(None) => {}
            }
            match MapTileRequest::try_from(url) {
                Ok(request) => {
                    if let Err(error) = map_tile.0.send(MapTileProxyEnvelope { request, responser })
                    {
                        let _ = error.into_inner().responser.0.send(SchemeResponse {
                            mime_type: "image/png".to_string(),
                            status_code: 200,
                            data: TRANSPARENT_PNG.to_vec(),
                        });
                    }
                    true
                }
                Err(Some(error)) => {
                    bevy_log::error!("map tile asset rejected url={url}: {error}");
                    let _ = responser.0.send(SchemeResponse {
                        mime_type: "text/plain".to_string(),
                        status_code: 400,
                        data: error.as_bytes().to_vec(),
                    });
                    true
                }
                Err(None) => false,
            }
        })));
    }
}
