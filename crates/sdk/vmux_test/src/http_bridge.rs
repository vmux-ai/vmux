use bevy_ecs::prelude::{ChildOf, Entity};
use vmux_ecs::UiSurface;
use vmux_http::{
    HeaderMap, HeaderName, HeaderValue, HttpCall, HttpReplyChannel, HttpRequest, HttpResponse,
    HttpServerPlugin, Method, TokioRuntimePlugin, WebSessionOps, WebSessionOutbox,
    WebSessionPlugin,
};

use crate::TestApp;

pub struct TestHttpBridge {
    pub bridge: Entity,
    pub page: Entity,
    pub token: String,
}

impl TestHttpBridge {
    fn request(method: Method, uri: &str, token: Option<&str>, body: Vec<u8>) -> HttpCall {
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::HOST,
            HeaderValue::from_static("127.0.0.1:3030"),
        );
        if let Some(token) = token {
            let value = HeaderValue::from_str(token).expect("valid token header");
            headers.insert(HeaderName::from_static("x-vmux-token"), value);
        }
        HttpCall(HttpRequest {
            method,
            uri: uri.parse().expect("valid uri"),
            headers,
            body,
            remote_addr: Some("127.0.0.1:42424".parse().unwrap()),
        })
    }
}

pub struct TestHttpApp<'a>(pub &'a mut TestApp);

impl TestHttpApp<'_> {
    pub fn mount_bridge(
        &mut self,
        url: &'static str,
        permissions: &'static [&'static str],
    ) -> TestHttpBridge {
        if !self.0.app.is_plugin_added::<TokioRuntimePlugin>() {
            self.0.app.add_plugins(TokioRuntimePlugin::default());
        }
        if !self.0.app.is_plugin_added::<HttpServerPlugin>() {
            self.0.app.add_plugins(HttpServerPlugin);
        }
        if !self.0.app.is_plugin_added::<WebSessionPlugin>() {
            self.0.app.add_plugins(WebSessionPlugin);
        }
        let world = self.0.app.world_mut();
        let surface = UiSurface::new(url, "Test HTTP Bridge", permissions).json();
        let page = world.spawn(surface).id();
        let session = WebSessionOps::create(page, url);
        let token = session.token.clone();
        let bridge = world.spawn((session, WebSessionOutbox::default())).id();
        self.0.app.update();
        TestHttpBridge {
            bridge,
            page,
            token,
        }
    }

    pub fn send(
        &mut self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Vec<u8>,
    ) -> HttpResponse {
        self.send_inner(None, method, uri, token, body)
    }

    pub fn send_to(
        &mut self,
        bridge: &TestHttpBridge,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Vec<u8>,
    ) -> HttpResponse {
        self.send_inner(Some(bridge.bridge), method, uri, token, body)
    }

    fn send_inner(
        &mut self,
        bridge: Option<Entity>,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Vec<u8>,
    ) -> HttpResponse {
        let HttpReplyChannel {
            responder,
            receiver: mut rx,
        } = HttpReplyChannel::default();
        let request = TestHttpBridge::request(method, uri, token, body);
        let mut entity = self.0.app.world_mut().spawn((request, responder));
        if let Some(parent) = bridge {
            entity.insert(ChildOf(parent));
        }
        self.0.app.update();
        rx.try_recv().expect("bridge must answer request")
    }

    pub fn poll_json(&mut self, bridge: &TestHttpBridge, since: u64) -> serde_json::Value {
        let uri = format!("/__vmux/ui/poll?since={since}");
        let response = self.send_to(bridge, Method::GET, &uri, Some(&bridge.token), Vec::new());
        serde_json::from_slice(response.body()).expect("valid poll json")
    }

    pub fn post_event_json(
        &mut self,
        bridge: &TestHttpBridge,
        id: &str,
        payload: serde_json::Value,
    ) -> HttpResponse {
        let body = serde_json::to_vec(&serde_json::json!({ "id": id, "payload": payload }))
            .expect("encode event json");
        self.send_to(
            bridge,
            Method::POST,
            "/__vmux/ui/event",
            Some(&bridge.token),
            body,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, Plugin};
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
        fn build(&self, app: &mut App) {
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
        let mut harness = TestApp::new(1_000).with_plugin(HttpCounterPlugin);
        let mut http = TestHttpApp(&mut harness);
        let bridge = http.mount_bridge(
            "http://127.0.0.1:3030/",
            &[HttpCounterState::PERMISSION, HttpBumpEvent::PERMISSION],
        );

        let reply = http.post_event_json(
            &bridge,
            HttpBumpEvent::id(),
            serde_json::json!({ "delta": 9 }),
        );
        assert_eq!(reply.status(), StatusCode::OK);

        let polled = http.poll_json(&bridge, 0);
        assert_eq!(polled["cursor"], 1);
        assert_eq!(polled["frames"][0]["payload"]["count"], 9);
    }
}
