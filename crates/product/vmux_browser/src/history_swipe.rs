use crate::native_history::{HistoryClaimRequest, HistoryInvalidate};
use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, MessageReader, MessageWriter, NonSend, Or,
    Populated, PopulatedMessageReader, Query, Res, SystemSet, With, Without,
};
use vmux_cef::core::prelude::{
    HistorySwipeDirection, HistorySwipeRaw, WebviewCommittedNavigationEvent,
};
use vmux_cef::prelude::{
    BinIpcBlocked, Browsers, HistorySwipeEventReceiver, execute_js, has_browser, page_url,
};
use vmux_contract::layout::surface::{Browser, SurfaceBlocked};
use vmux_ecs::{CascadeRemovePlugin, DomainSet, PipelinePlugin};
use vmux_page::HistorySwipe;

use crate::{NavigationOperation, WebviewLoadCompleted};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum HistorySwipePhase {
    Prepare,
    Sync,
}

pub(crate) struct HistorySwipePlugin;

impl Plugin for HistorySwipePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            CascadeRemovePlugin::<Browser, Installation>::default(),
        ))
        .add_message::<HistorySwipeRaw>()
        .configure_sets(
            Update,
            (HistorySwipePhase::Prepare, HistorySwipePhase::Sync)
                .chain()
                .after(crate::BrowserLoadSet)
                .after(crate::native_history::NativeHistoryReceiveSet)
                .before(DomainSet::Domain),
        )
        .add_systems(
            Update,
            (initialize, receive)
                .chain()
                .in_set(HistorySwipePhase::Prepare),
        )
        .add_systems(
            Update,
            (invalidate, install, dispatch)
                .chain()
                .in_set(HistorySwipePhase::Sync),
        );
    }
}

#[derive(Component, Default)]
struct Installation {
    token: String,
}

impl From<uuid::Uuid> for Installation {
    fn from(id: uuid::Uuid) -> Self {
        Self {
            token: id.simple().to_string(),
        }
    }
}

fn initialize(
    owners: Populated<Entity, (With<Browser>, Without<Installation>)>,
    mut commands: Commands,
) {
    for owner in &owners {
        commands.entity(owner).insert(Installation::default());
    }
}

fn receive(receiver: Res<HistorySwipeEventReceiver>, mut events: MessageWriter<HistorySwipeRaw>) {
    while let Some(event) = receiver.0.try_recv() {
        events.write(event);
    }
}

fn invalidate(
    mut navigated: MessageReader<WebviewCommittedNavigationEvent>,
    browsers: NonSend<Browsers>,
    #[cfg(test)] test_urls: Option<Res<tests::TestDocumentUrls>>,
    mut installations: Query<(Entity, &mut Installation), With<Browser>>,
    mut commands: Commands,
) {
    for event in navigated.read() {
        if event.is_main_frame {
            commands.trigger(HistoryInvalidate {
                surface: event.webview,
                at: event.at,
            });
            if let Ok((_, mut installation)) = installations.get_mut(event.webview) {
                installation.token.clear();
            }
        }
    }
    for (webview, mut installation) in &mut installations {
        #[cfg(test)]
        let available = test_urls.as_ref().map_or_else(
            || has_browser(&browsers, webview),
            |urls| urls.0.contains_key(&webview),
        );
        #[cfg(not(test))]
        let available = has_browser(&browsers, webview);
        if !available {
            installation.token.clear();
        }
    }
}

fn install(
    mut loaded: PopulatedMessageReader<WebviewLoadCompleted>,
    browsers: NonSend<Browsers>,
    #[cfg(test)] test_urls: Option<Res<tests::TestDocumentUrls>>,
    mut installations: Query<&mut Installation, With<Browser>>,
    mut commands: Commands,
) {
    for event in loaded.read() {
        commands.trigger(HistoryInvalidate {
            surface: event.webview,
            at: event.at,
        });
        let Ok(mut current) = installations.get_mut(event.webview) else {
            continue;
        };
        current.token.clear();
        #[cfg(test)]
        let url = test_urls.as_ref().map_or_else(
            || page_url(&browsers, &event.webview),
            |urls| urls.0.get(&event.webview).cloned(),
        );
        #[cfg(not(test))]
        let url = page_url(&browsers, &event.webview);
        let Some(url) = url else {
            continue;
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let installation = Installation::from(uuid::Uuid::new_v4());
        let recognizer = HistorySwipe::from("emit(direction, token);").0;
        let script = format!(
            "(() => {{ const emit = window.cef?.historySwipe; if (typeof emit !== 'function') return; const token = '{}'; {recognizer} }})();",
            installation.token,
        );
        if page_url(&browsers, &event.webview).is_some() {
            execute_js(&browsers, &event.webview, &script);
            *current = installation;
        }
    }
}

fn dispatch(
    mut events: PopulatedMessageReader<HistorySwipeRaw>,
    browsers: NonSend<Browsers>,
    #[cfg(test)] test_urls: Option<Res<tests::TestDocumentUrls>>,
    installations: Query<&Installation, With<Browser>>,
    blocked: Query<(), Or<(With<BinIpcBlocked>, With<SurfaceBlocked>)>>,
    mut commands: Commands,
) {
    for event in events.read() {
        if blocked.contains(event.webview) {
            continue;
        }
        let Ok(installation) = installations.get(event.webview) else {
            continue;
        };
        #[cfg(test)]
        let url = test_urls.as_ref().map_or_else(
            || page_url(&browsers, &event.webview),
            |urls| urls.0.get(&event.webview).cloned(),
        );
        #[cfg(not(test))]
        let url = page_url(&browsers, &event.webview);
        let Some(url) = url else {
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
        commands.trigger(HistoryClaimRequest {
            surface: event.webview,
            operation,
            at: event.at,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NavigationRequest;
    use crate::present::PaneFrame;
    use bevy_ecs::message::{MessageCursor, Messages};
    use bevy_ecs::prelude::{ChildOf, Resource};
    use bevy_math::prelude::Vec2;
    use bevy_window::prelude::Window;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    use vmux_cef::prelude::HostWindow;
    use vmux_contract::layout::surface::Current;
    use vmux_contract::layout::window::WindowHost;
    use vmux_ecs::PageMetadata;
    use vmux_ecs::channel::ChannelSender;
    use vmux_ecs::input::{NativeWheelInput, WheelPhase};

    #[derive(Resource, Default)]
    pub(super) struct TestDocumentUrls(pub(super) HashMap<Entity, String>);

    struct InstallationFixture {
        app: App,
        owner: Entity,
    }

    impl InstallationFixture {
        fn new() -> Self {
            let mut app = App::new();
            let (_, receiver) = ChannelSender::bounded(32);
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                crate::native_history::NativeHistoryPlugin,
                HistorySwipePlugin,
            ))
            .insert_non_send(Browsers::default())
            .insert_resource(HistorySwipeEventReceiver(receiver.0))
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_message::<NavigationRequest>();
            let owner = app.world_mut().spawn(Browser).id();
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
            let (_, receiver) = ChannelSender::bounded(32);
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                crate::native_history::NativeHistoryPlugin,
                HistorySwipePlugin,
            ))
            .add_message::<NativeWheelInput>()
            .insert_non_send(Browsers::default())
            .insert_resource(HistorySwipeEventReceiver(receiver.0))
            .init_resource::<TestDocumentUrls>()
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_message::<NavigationRequest>();
            let window = app.world_mut().spawn(Window::default()).id();
            let stack = app
                .world_mut()
                .spawn((HostWindow(window), WindowHost(window)))
                .id();
            let owner = app
                .world_mut()
                .spawn((
                    Browser,
                    PaneFrame {
                        left: 10.0,
                        top: 20.0,
                        width: 200.0,
                        height: 100.0,
                    },
                    ChildOf(stack),
                ))
                .id();
            app.world_mut().entity_mut(stack).insert(Current {
                surface: Some(owner),
                metadata: PageMetadata::default(),
            });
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
        let installation = Installation::from(uuid::Uuid::new_v4());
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
            .remove::<Browser>();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .insert(Browser);
        assert!(!fixture.accepts(&event));
        fixture.app.update();
        assert!(!fixture.accepts(&event));
    }

    #[test]
    fn a_missing_native_browser_retires_its_document_token() {
        let mut fixture = InstallationFixture::new();
        let installation = Installation::from(uuid::Uuid::new_v4());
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
        let installation = Installation::from(uuid::Uuid::new_v4());
        let token = installation.token.clone();
        fixture.set_installation(installation);
        let expected = vec![NavigationRequest::from((
            fixture.owner,
            NavigationOperation::Back,
        ))];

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
        let next = Installation::from(uuid::Uuid::new_v4());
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
