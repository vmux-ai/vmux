use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_asset::{AssetEvent, AssetServer, Assets, Handle, LoadState};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::{
    Added, ApplyDeferred, Changed, Commands, Entity, IntoScheduleConfigs, NonSend, Or, Query, Res,
    ResMut, Resource,
};
use bevy_log::error;
use bevy_tasks::IoTaskPool;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_ecs::channel::ChannelSender;

use crate::browser_process::custom_scheme::{
    RawMediaRequestReceiver, RawMediaRequestSender, SchemeRequestReceiver, SchemeRequestSender,
    asset_load_path_from_request_url_with,
};
use crate::common::custom_scheme::asset_loader::SchemeResponseHandle;
use crate::common::{ResolvedWebviewUri, WebviewSource};
use crate::core::prelude::{Browsers, MessageLoopWake, Responser, SchemeResponse, reload_all};
use crate::embedded_page::EmbeddedPageEnvConfig;
use crate::media_raw::{MediaAllowlistPermissions, denied_raw_media_response};
use crate::storage::build_raw_media_response;

const MAX_RETAINED_SCHEME_ASSETS: usize = 512;

#[derive(Resource, Clone)]
pub struct CustomSchemeProxy(pub Arc<dyn Fn(&str, Responser) -> bool + Send + Sync>);

#[derive(Resource, Default)]
struct LoadedSchemeAssetCache {
    handles: HashSet<Handle<SchemeResponse>>,
    order: VecDeque<Handle<SchemeResponse>>,
}

fn retain_loaded_scheme_asset(cache: &mut LoadedSchemeAssetCache, handle: Handle<SchemeResponse>) {
    if cache.handles.insert(handle.clone()) {
        cache.order.push_back(handle);
        while cache.order.len() > MAX_RETAINED_SCHEME_ASSETS {
            if let Some(evicted) = cache.order.pop_front() {
                cache.handles.remove(&evicted);
            }
        }
    }
}

pub(super) struct ResponserPlugin;

impl Plugin for ResponserPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        let (raw_tx, raw_rx) = ChannelSender::unbounded();
        app.init_resource::<LoadedSchemeAssetCache>()
            .init_resource::<MediaAllowlistPermissions>()
            .insert_resource(SchemeRequestSender(tx))
            .insert_resource(SchemeRequestReceiver(rx.0))
            .insert_resource(RawMediaRequestSender(raw_tx))
            .insert_resource(RawMediaRequestReceiver(raw_rx.0))
            .add_systems(PreUpdate, resolve_webview_source)
            .add_systems(
                Update,
                (
                    (coming_request, ApplyDeferred, responser).chain(),
                    serve_raw_media_requests,
                    hot_reload.run_if(any_changed_assets),
                ),
            );
    }
}

fn any_changed_assets(mut er: MessageReader<AssetEvent<SchemeResponse>>) -> bool {
    er.read()
        .any(|event| matches!(event, AssetEvent::Modified { .. }))
}

fn resolve_webview_source(
    mut commands: Commands,
    query: Query<
        (Entity, &WebviewSource, Option<&ResolvedWebviewUri>),
        Or<(Added<WebviewSource>, Changed<WebviewSource>)>,
    >,
) {
    for (entity, source, existing_resolved) in query.iter() {
        if existing_resolved.is_some_and(|resolved| resolved.0 == source.0) {
            continue;
        }
        commands
            .entity(entity)
            .insert(ResolvedWebviewUri(source.0.clone()));
    }
}

fn coming_request(
    mut commands: Commands,
    requester_receiver: Res<SchemeRequestReceiver>,
    asset_server: Res<AssetServer>,
    embedded_config: Option<Res<EmbeddedPageEnvConfig>>,
    proxy: Option<Res<CustomSchemeProxy>>,
) {
    while let Some(request) = requester_receiver.0.try_recv() {
        if let Some(proxy) = proxy.as_deref()
            && !request.url.is_empty()
            && (proxy.0)(&request.url, request.responser.clone())
        {
            continue;
        }
        let uri = if request.uri.is_empty() && !request.url.is_empty() {
            let config = embedded_config.as_deref().cloned().unwrap_or_default();
            asset_load_path_from_request_url_with(&request.url, &config)
        } else {
            request.uri
        };
        commands.spawn((
            SchemeResponseHandle(asset_server.load(uri)),
            request.responser,
        ));
    }
}

fn serve_raw_media_requests(
    receiver: Res<RawMediaRequestReceiver>,
    allowlist: Res<MediaAllowlistPermissions>,
) {
    while let Some(request) = receiver.0.try_recv() {
        let canon = crate::storage::canonicalize_or_self(&request.path);
        if !allowlist.paths.contains(&canon) {
            let _ = request
                .reply
                .send(denied_raw_media_response(404, "text/plain"));
            continue;
        }
        let allowlist = allowlist.clone();
        IoTaskPool::get()
            .spawn(async move {
                let response = build_raw_media_response(&request.path, &allowlist);
                let _ = request.reply.send(response);
            })
            .detach();
    }
}

fn responser(
    mut commands: Commands,
    mut loaded: ResMut<LoadedSchemeAssetCache>,
    responses: Res<Assets<SchemeResponse>>,
    asset_server: Res<AssetServer>,
    handles: Query<(Entity, &SchemeResponseHandle, &Responser)>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    wake_policy: Option<Res<MessageLoopWake>>,
) {
    let mut pending = false;
    for (entity, handle, responser) in &handles {
        if let Some(response) = responses.get(&handle.0) {
            let _ = responser.0.send(response.clone());
            commands.entity(entity).despawn();
            retain_loaded_scheme_asset(&mut loaded, handle.0.clone());
        } else if matches!(asset_server.load_state(&handle.0), LoadState::Failed(_)) {
            error!("custom scheme asset load failed: {:?}", handle.0.path());
            let _ = responser.0.send(SchemeResponse {
                mime_type: "text/plain".to_string(),
                status_code: 404,
                data: b"Asset load failed".to_vec(),
            });
            commands.entity(entity).despawn();
        } else {
            pending = true;
        }
    }
    if pending {
        if let Some(wake_policy) = wake_policy {
            let () = (&*wake_policy).into();
        }
        if let Some(proxy) = proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }
}

fn hot_reload(browsers: NonSend<Browsers>) {
    reload_all(&browsers);
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use bevy_app::{App, TaskPoolPlugin};
    use bevy_asset::io::AssetSourceBuilder;
    use bevy_asset::io::memory::MemoryAssetReader;
    use bevy_asset::{AssetApp, AssetPlugin};
    use vmux_ecs::channel::ChannelSender;
    use vmux_time::{ClockHandle, Instant};

    use super::CustomSchemeProxy;
    use crate::browser_process::custom_scheme::{SchemeRequest, SchemeRequestSender};
    use crate::common::custom_scheme::CustomSchemePlugin;
    use crate::core::prelude::{MessageLoopWake, Responser, SchemeResponse};

    #[test]
    fn asset_requests_wake_the_loop_in_the_receiving_update_and_settle_after_delivery() {
        let reader = MemoryAssetReader::default();
        let css = "body { background: #123456; }";
        reader.root.insert_asset_text(Path::new("index.css"), css);
        let policy = MessageLoopWake::default();
        let _ = MessageLoopWake::from((&policy, Duration::from_secs(1)));
        let mut app = App::new();
        app.add_plugins(TaskPoolPlugin::default())
            .register_asset_source(
                "test",
                AssetSourceBuilder::new(move || Box::new(reader.clone())),
            )
            .add_plugins((AssetPlugin::default(), CustomSchemePlugin))
            .insert_resource(policy.clone());
        let (tx, rx) = ChannelSender::bounded(1);
        app.world()
            .resource::<SchemeRequestSender>()
            .send(SchemeRequest {
                uri: "test://index.css".to_string(),
                url: String::new(),
                responser: Responser(tx),
            })
            .expect("send cef request");

        app.update();

        assert_eq!(Duration::from(&policy), Duration::from_millis(16));
        let clock = ClockHandle::default();
        let deadline = Instant::from(&clock) + Duration::from_secs(2);
        let response = loop {
            if let Some(response) = rx.try_recv() {
                break response;
            }
            assert!(
                Instant::from(&clock) < deadline,
                "CSS response was not delivered"
            );
            thread::yield_now();
            app.update();
        };
        assert_eq!(response.status_code, 200);
        assert_eq!(response.mime_type, "text/css");
        assert_eq!(response.data, css.as_bytes());

        thread::sleep(Duration::from_millis(300));
        app.update();

        assert_eq!(Duration::from(&policy), Duration::from_secs(1));
    }

    #[test]
    fn custom_scheme_proxy_intercepts_matching_requests_before_asset_loader() {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            CustomSchemePlugin,
        ))
        .insert_resource(CustomSchemeProxy(Arc::new(|url, responser| {
            if url == "vmux://favicon/host/github.com.png" {
                let _ = responser.0.send(SchemeResponse {
                    mime_type: "image/png".to_string(),
                    status_code: 200,
                    data: b"\x89PNG".to_vec(),
                });
                return true;
            }
            false
        })));
        let (tx, rx) = ChannelSender::bounded(1);
        app.world()
            .resource::<SchemeRequestSender>()
            .send(SchemeRequest {
                uri: String::new(),
                url: "vmux://favicon/host/github.com.png".to_string(),
                responser: Responser(tx),
            })
            .expect("send cef request");

        app.update();

        let response = rx.try_recv().expect("proxy should answer immediately");
        assert_eq!(response.status_code, 200);
        assert_eq!(response.mime_type, "image/png");
        assert_eq!(response.data, b"\x89PNG");
    }
}
