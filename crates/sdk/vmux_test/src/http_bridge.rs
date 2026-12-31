use bevy_ecs::prelude::{ChildOf, Entity};
use http::header::HOST;
use vmux_ecs::UiSurface;
use vmux_http::{
    AsyncRuntimePlugin, Call, HeaderMap, HeaderName, HeaderValue, HttpServerPlugin, Method,
    ReplyChannel, Request, Response, WebSession, WebSessionOutbox, WebSessionPlugin,
};

use crate::App;

pub struct HttpBridge {
    pub bridge: Entity,
    pub page: Entity,
    pub token: String,
}

struct HttpBridgeCall(Call);

impl From<(Method, &str, Option<&str>, Vec<u8>)> for HttpBridgeCall {
    fn from((method, uri, token, body): (Method, &str, Option<&str>, Vec<u8>)) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("127.0.0.1:3030"));
        if let Some(token) = token {
            let value = HeaderValue::from_str(token).expect("valid token header");
            headers.insert(HeaderName::from_static("x-vmux-token"), value);
        }
        Self(Call(Request {
            method,
            uri: uri.parse().expect("valid uri"),
            headers,
            body,
            remote_addr: Some("127.0.0.1:42424".parse().expect("valid loopback addr")),
        }))
    }
}

pub struct HttpApp<'a>(pub &'a mut App);

impl From<(&mut HttpApp<'_>, &'static str, &'static [&'static str])> for HttpBridge {
    fn from(
        (app, url, permissions): (&mut HttpApp<'_>, &'static str, &'static [&'static str]),
    ) -> Self {
        if !app.0.app.is_plugin_added::<AsyncRuntimePlugin>() {
            app.0.app.add_plugins(AsyncRuntimePlugin::default());
        }
        if !app.0.app.is_plugin_added::<HttpServerPlugin>() {
            app.0.app.add_plugins(HttpServerPlugin);
        }
        if !app.0.app.is_plugin_added::<WebSessionPlugin>() {
            app.0.app.add_plugins(WebSessionPlugin);
        }
        let world = app.0.app.world_mut();
        let surface = UiSurface::new(url, "Test HTTP Bridge", permissions).json();
        let page = world.spawn(surface).id();
        let session = WebSession::from((page, url));
        let token = session.token.clone();
        let bridge = world.spawn((session, WebSessionOutbox::default())).id();
        app.0.app.update();
        Self {
            bridge,
            page,
            token,
        }
    }
}

pub struct HttpBridgeResponse(pub Response);

impl
    From<(
        &mut HttpApp<'_>,
        Option<&HttpBridge>,
        Method,
        &str,
        Option<&str>,
        Vec<u8>,
    )> for HttpBridgeResponse
{
    fn from(
        (app, bridge, method, uri, token, body): (
            &mut HttpApp<'_>,
            Option<&HttpBridge>,
            Method,
            &str,
            Option<&str>,
            Vec<u8>,
        ),
    ) -> Self {
        let ReplyChannel {
            responder,
            receiver: mut rx,
        } = ReplyChannel::default();
        let request = HttpBridgeCall::from((method, uri, token, body)).0;
        let mut entity = app.0.app.world_mut().spawn((request, responder));
        if let Some(parent) = bridge {
            entity.insert(ChildOf(parent.bridge));
        }
        app.0.app.update();
        Self(rx.try_recv().expect("bridge must answer request"))
    }
}

pub struct HttpBridgePollJson(pub serde_json::Value);

impl From<(&mut HttpApp<'_>, &HttpBridge, u64)> for HttpBridgePollJson {
    fn from((app, bridge, since): (&mut HttpApp<'_>, &HttpBridge, u64)) -> Self {
        let uri = format!("/__vmux/ui/poll?since={since}");
        let response = HttpBridgeResponse::from((
            app,
            Some(bridge),
            Method::GET,
            uri.as_str(),
            Some(bridge.token.as_str()),
            Vec::new(),
        ))
        .0;
        Self(serde_json::from_slice(response.body.as_ref()).expect("valid poll json"))
    }
}

impl From<(&mut HttpApp<'_>, &HttpBridge, &str, serde_json::Value)> for HttpBridgeResponse {
    fn from(
        (app, bridge, id, payload): (&mut HttpApp<'_>, &HttpBridge, &str, serde_json::Value),
    ) -> Self {
        let body = serde_json::to_vec(&serde_json::json!({ "id": id, "payload": payload }))
            .expect("encode event json");
        Self::from((
            app,
            Some(bridge),
            Method::POST,
            "/__vmux/ui/event",
            Some(bridge.token.as_str()),
            body,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App as BevyApp, Plugin};
    use bevy_ecs::prelude::{On, ResMut, Resource};
    use vmux_api::BinEvent;
    use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
    use vmux_http::StatusCode;

    #[vmux_api::ui_state(Default, Eq)]
    struct HttpCounterState {
        count: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct HttpBumpEvent {
        delta: i32,
    }

    #[derive(Resource, Default)]
    struct Total(i32);

    struct HttpCounterPlugin;

    impl Plugin for HttpCounterPlugin {
        fn build(&self, app: &mut BevyApp) {
            app.init_resource::<Total>()
                .add_plugins(UiPlugin::<HttpCounterState, HttpBumpEvent>::default())
                .add_observer(on_bump);
        }
    }

    fn on_bump(
        trigger: On<UiEvent<HttpBumpEvent>>,
        mut total: ResMut<Total>,
        mut writer: UiStateWriter<HttpCounterState>,
    ) {
        total.0 += trigger.event().delta;
        writer.push(trigger.event().page, HttpCounterState { count: total.0 });
    }

    #[test]
    fn test_http_app_round_trips_json_events_and_poll_frames() {
        let mut harness = App::new(1_000).with_plugin(HttpCounterPlugin);
        let mut http = HttpApp(&mut harness);
        let bridge = HttpBridge::from((
            &mut http,
            "http://127.0.0.1:3030/",
            [HttpCounterState::PERMISSION, HttpBumpEvent::PERMISSION].as_slice(),
        ));

        let reply = HttpBridgeResponse::from((
            &mut http,
            &bridge,
            HttpBumpEvent::id(),
            serde_json::json!({ "delta": 9 }),
        ))
        .0;
        assert_eq!(reply.status, StatusCode::OK);

        let polled = HttpBridgePollJson::from((&mut http, &bridge, 0)).0;
        assert_eq!(polled["cursor"], 1);
        assert_eq!(polled["frames"][0]["payload"]["count"], 9);
    }
}
