use crate::native_history::HistoryClaims;
use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    App, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageReader,
    MessageWriter, NonSend, On, Or, Plugin, Query, Remove, Res, Update, With, Without,
};
use bevy_cef::core::prelude::{HistorySwipeDirection, HistorySwipeRaw};
use bevy_cef::prelude::{BinIpcBlocked, Browsers, HistorySwipeEventReceiver};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_page::HistorySwipe;

use crate::{NavigationOperation, NavigationRequest, WebviewLoadCompleted};

pub(crate) struct HistorySwipePlugin;

impl Plugin for HistorySwipePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<HistorySwipeRaw>()
            .add_observer(retire)
            .add_systems(
                Update,
                (initialize, receive, invalidate, install, dispatch)
                    .chain()
                    .after(crate::BrowserLoadSet)
                    .after(crate::native_history::NativeHistoryReceiveSet)
                    .before(DomainSet::Domain),
            );
    }
}

#[derive(Component, Default)]
struct Installation {
    token: String,
}

impl Installation {
    fn new() -> Self {
        Self {
            token: uuid::Uuid::new_v4().simple().to_string(),
        }
    }
}

fn initialize(
    owners: Query<Entity, (With<vmux_layout::Browser>, Without<Installation>)>,
    mut commands: Commands,
) {
    for owner in &owners {
        commands.entity(owner).insert(Installation::default());
    }
}

#[derive(SystemParam)]
struct NativeDocuments<'w> {
    browsers: NonSend<'w, Browsers>,
    #[cfg(test)]
    test_urls: Option<Res<'w, tests::TestDocumentUrls>>,
}

impl NativeDocuments<'_> {
    fn available(&self, owner: Entity) -> bool {
        #[cfg(test)]
        if let Some(urls) = &self.test_urls {
            return urls.0.contains_key(&owner);
        }
        self.browsers.has_browser(owner)
    }

    fn url(&self, owner: Entity) -> Option<String> {
        #[cfg(test)]
        if let Some(urls) = &self.test_urls {
            return urls.0.get(&owner).cloned();
        }
        self.browsers.page_url(&owner)
    }

    fn inject(&self, owner: Entity, script: &str) -> bool {
        if self.browsers.page_url(&owner).is_none() {
            return false;
        }
        self.browsers.execute_js(&owner, script);
        true
    }
}

fn receive(receiver: Res<HistorySwipeEventReceiver>, mut events: MessageWriter<HistorySwipeRaw>) {
    while let Ok(event) = receiver.0.try_recv() {
        events.write(event);
    }
}

fn invalidate(
    mut navigated: MessageReader<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>,
    native: NativeDocuments,
    mut installations: Query<(Entity, &mut Installation), With<vmux_layout::Browser>>,
    mut history: HistoryClaims,
) {
    for event in navigated.read() {
        if event.is_main_frame {
            history.invalidate(event.webview, event.at);
            if let Ok((_, mut installation)) = installations.get_mut(event.webview) {
                installation.token.clear();
            }
        }
    }
    for (webview, mut installation) in &mut installations {
        if !native.available(webview) {
            installation.token.clear();
        }
    }
}

fn install(
    mut loaded: MessageReader<WebviewLoadCompleted>,
    native: NativeDocuments,
    mut installations: Query<&mut Installation, With<vmux_layout::Browser>>,
    mut history: HistoryClaims,
) {
    for event in loaded.read() {
        history.invalidate(event.webview, event.at);
        let Ok(mut current) = installations.get_mut(event.webview) else {
            continue;
        };
        current.token.clear();
        let Some(url) = native.url(event.webview) else {
            continue;
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let installation = Installation::new();
        let recognizer = HistorySwipe::script("emit(direction, token);");
        let script = format!(
            "(() => {{ const emit = window.cef?.historySwipe; if (typeof emit !== 'function') return; const token = '{}'; {recognizer} }})();",
            installation.token,
        );
        if native.inject(event.webview, &script) {
            *current = installation;
        }
    }
}

fn dispatch(
    mut events: MessageReader<HistorySwipeRaw>,
    native: NativeDocuments,
    installations: Query<&Installation, With<vmux_layout::Browser>>,
    blocked: Query<
        (),
        Or<(
            With<BinIpcBlocked>,
            With<vmux_layout::hosted_page::SurfaceBlocked>,
        )>,
    >,
    mut requests: MessageWriter<NavigationRequest>,
    mut history: HistoryClaims,
) {
    for event in events.read() {
        if blocked.contains(event.webview) {
            continue;
        }
        let Ok(installation) = installations.get(event.webview) else {
            continue;
        };
        let Some(url) = native.url(event.webview) else {
            continue;
        };
        if installation.token.is_empty()
            || installation.token != event.token
            || event.page_url != url
        {
            continue;
        }
        let operation = match event.direction {
            HistorySwipeDirection::Back => NavigationOperation::Back,
            HistorySwipeDirection::Forward => NavigationOperation::Forward,
        };
        if !history.claim(event.webview, operation, event.at) {
            continue;
        }
        requests.write(NavigationRequest::surface(event.webview, operation));
    }
}

fn retire(removed: On<Remove<vmux_layout::Browser>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<Installation>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::PaneFrame;
    use bevy::ecs::message::{MessageCursor, Messages};
    use bevy::prelude::{ChildOf, Resource, Vec2, Window};
    use bevy_cef::prelude::HostWindow;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    use vmux_ecs::PageMetadata;
    use vmux_input::{NativeWheelInput, WheelPhase};

    #[derive(Resource, Default)]
    pub(super) struct TestDocumentUrls(pub(super) HashMap<Entity, String>);

    struct InstallationFixture {
        app: App,
        owner: Entity,
    }

    impl InstallationFixture {
        fn new() -> Self {
            let mut app = App::new();
            let (_, receiver) = async_channel::bounded(32);
            app.add_plugins((
                bevy::prelude::MinimalPlugins,
                crate::native_history::NativeHistoryPlugin,
                HistorySwipePlugin,
            ))
            .insert_non_send(Browsers::default())
            .insert_resource(HistorySwipeEventReceiver(receiver))
            .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_message::<NavigationRequest>();
            let owner = app.world_mut().spawn(vmux_layout::Browser).id();
            app.update();
            Self { app, owner }
        }

        fn accepts(&self, event: &HistorySwipeRaw) -> bool {
            self.app
                .world()
                .get::<Installation>(self.owner)
                .is_some_and(|installation| {
                    !installation.token.is_empty() && installation.token == event.token
                })
        }
    }

    struct DispatchFixture {
        app: App,
        window: Entity,
        owner: Entity,
        requests: MessageCursor<NavigationRequest>,
        next_at: Instant,
    }

    impl DispatchFixture {
        fn new(initial_url: &str) -> Self {
            let mut app = App::new();
            let (_, receiver) = async_channel::bounded(32);
            app.add_plugins((
                bevy::prelude::MinimalPlugins,
                vmux_input::WheelPlugin,
                crate::native_history::NativeHistoryPlugin,
                HistorySwipePlugin,
            ))
            .insert_non_send(Browsers::default())
            .insert_resource(HistorySwipeEventReceiver(receiver))
            .init_resource::<TestDocumentUrls>()
            .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_message::<NavigationRequest>();
            let window = app.world_mut().spawn(Window::default()).id();
            let stack = app.world_mut().spawn(HostWindow(window)).id();
            let owner = app
                .world_mut()
                .spawn((
                    vmux_layout::Browser,
                    PaneFrame {
                        left: 10.0,
                        top: 20.0,
                        width: 200.0,
                        height: 100.0,
                    },
                    ChildOf(stack),
                ))
                .id();
            app.world_mut()
                .entity_mut(stack)
                .insert(vmux_layout::page_slot::Current::new(
                    Some(owner),
                    PageMetadata::default(),
                ));
            app.world_mut()
                .resource_mut::<TestDocumentUrls>()
                .0
                .insert(owner, initial_url.to_string());
            app.update();
            Self {
                app,
                window,
                owner,
                requests: Default::default(),
                next_at: Instant::now(),
            }
        }

        fn set_document_url(&mut self, url: &str) {
            self.app
                .world_mut()
                .resource_mut::<TestDocumentUrls>()
                .0
                .insert(self.owner, url.to_string());
        }

        fn set_installation(&mut self, installation: Installation) {
            self.app
                .world_mut()
                .entity_mut(self.owner)
                .insert(installation);
        }

        fn dispatch_back(&mut self, page_url: &str, token: &str) -> Vec<NavigationRequest> {
            let at = self.next_at;
            self.next_at += Duration::from_millis(20);
            for (phase, delta, offset_ms) in [
                (WheelPhase::Begin, Vec2::ZERO, 0),
                (WheelPhase::Changed, Vec2::new(-200.0, 0.0), 16),
            ] {
                self.app.world_mut().write_message(NativeWheelInput {
                    window: Some(self.window),
                    position: Vec2::new(50.0, 50.0),
                    delta,
                    phase,
                    at: at + Duration::from_millis(offset_ms),
                    has_native_event: true,
                    precise: true,
                    modifiers: Default::default(),
                });
            }
            self.app.world_mut().write_message(HistorySwipeRaw {
                at: at + Duration::from_millis(17),
                webview: self.owner,
                page_url: page_url.to_string(),
                token: token.to_string(),
                direction: HistorySwipeDirection::Back,
            });
            self.app.update();
            self.requests
                .read(self.app.world().resource::<Messages<NavigationRequest>>())
                .copied()
                .collect()
        }
    }

    #[test]
    fn browser_reattachment_cannot_reuse_a_retired_document_token() {
        let mut fixture = InstallationFixture::new();
        let installation = Installation::new();
        let event = HistorySwipeRaw {
            at: Instant::now(),
            webview: fixture.owner,
            page_url: "https://example.com/".to_string(),
            token: installation.token.clone(),
            direction: HistorySwipeDirection::Back,
        };
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .insert(installation);
        assert!(fixture.accepts(&event));
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .remove::<vmux_layout::Browser>();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .insert(vmux_layout::Browser);
        assert!(!fixture.accepts(&event));
        fixture.app.update();
        assert!(!fixture.accepts(&event));
    }

    #[test]
    fn a_missing_native_browser_retires_its_document_token() {
        let mut fixture = InstallationFixture::new();
        let installation = Installation::new();
        let event = HistorySwipeRaw {
            at: Instant::now(),
            webview: fixture.owner,
            page_url: "https://example.com/".to_string(),
            token: installation.token.clone(),
            direction: HistorySwipeDirection::Forward,
        };
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .insert(installation);
        assert!(fixture.accepts(&event));
        fixture.app.update();
        assert!(!fixture.accepts(&event));
    }

    #[test]
    fn a_previous_document_cannot_reuse_a_history_notification() {
        let mut fixture = DispatchFixture::new("https://example.com/");
        let installation = Installation::new();
        let token = installation.token.clone();
        fixture.set_installation(installation);
        let expected = vec![NavigationRequest::surface(
            fixture.owner,
            NavigationOperation::Back,
        )];

        assert_eq!(
            fixture.dispatch_back("https://example.com/", &token),
            expected
        );

        fixture.set_document_url("https://example.com/next");
        assert!(
            fixture
                .dispatch_back("https://example.com/", &token)
                .is_empty()
        );

        fixture.set_document_url("https://example.com/");
        let next = Installation::new();
        let next_token = next.token.clone();
        fixture.set_installation(next);
        assert!(
            fixture
                .dispatch_back("https://example.com/", &token)
                .is_empty()
        );

        assert!(
            fixture
                .dispatch_back("https://other.example.com/", &next_token)
                .is_empty()
        );

        fixture.set_document_url("https://example.com/next#section");
        assert_eq!(
            fixture.dispatch_back("https://example.com/next#section", &next_token),
            expected
        );

        fixture.set_installation(Installation::default());
        assert!(
            fixture
                .dispatch_back("https://example.com/next#section", "")
                .is_empty()
        );
    }
}
