use bevy_app::{App, Plugin, Update};
#[cfg(feature = "host")]
use bevy_cef::core::prelude::{CefTransitionCore, WebviewCommittedNavigationEvent};
use bevy_ecs::prelude::*;
use vmux_api::VmuxRoute;
#[cfg(feature = "host")]
use vmux_ecs::page::{PageReady, PrewarmedPage};
use vmux_ecs::{
    CreatedAt, LastVisitedAt, Operation, OperationState, Order, PageMetadata, TransitionType,
    UnixMillis, Url, Visit, VisitCount, VisitedUrl,
};

pub struct HistorySpawnPlugin;

impl Plugin for HistorySpawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<vmux_ecs::event::RecordVisitRequest>()
            .add_observer(apply);
        #[cfg(feature = "host")]
        app.add_systems(
            Update,
            (
                committed.run_if(on_message::<WebviewCommittedNavigationEvent>),
                requested.run_if(on_message::<vmux_ecs::event::RecordVisitRequest>),
                ready,
                record.run_if(any_with_component::<Recording>),
            )
                .chain()
                .in_set(HistoryWriteSet),
        );
        #[cfg(not(feature = "host"))]
        app.add_systems(
            Update,
            (
                requested.run_if(on_message::<vmux_ecs::event::RecordVisitRequest>),
                record.run_if(any_with_component::<Recording>),
            )
                .chain()
                .in_set(HistoryWriteSet),
        );
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct HistoryWriteSet;

#[derive(Component)]
struct Recording;

#[cfg(feature = "host")]
fn committed(
    mut events: MessageReader<WebviewCommittedNavigationEvent>,
    orders: Query<&Order, With<Recording>>,
    browsers: Query<&PageMetadata, Without<Url>>,
    mut commands: Commands,
) {
    let mut next = 0;
    for order in &orders {
        next = next.max(order.0.saturating_add(1));
    }
    for event in events.read() {
        if !event.is_main_frame || event.url.is_empty() || VmuxRoute::parse(&event.url).is_some() {
            continue;
        }
        let mut metadata = PageMetadata {
            url: event.url.clone(),
            ..Default::default()
        };
        if let Ok(browser) = browsers.get(event.webview)
            && browser.url == event.url
        {
            if !browser.title.is_empty() {
                metadata.title.clone_from(&browser.title);
            }
            if !browser.icon.is_none() {
                metadata.icon.clone_from(&browser.icon);
            }
        }
        let transition = if event.qualifiers.forward_back {
            TransitionType::BackForward
        } else if event.qualifiers.client_redirect || event.qualifiers.server_redirect {
            TransitionType::Redirect
        } else {
            match event.transition {
                CefTransitionCore::Reload => TransitionType::Reload,
                CefTransitionCore::Explicit
                | CefTransitionCore::Generated
                | CefTransitionCore::Keyword
                | CefTransitionCore::KeywordGenerated => TransitionType::Typed,
                CefTransitionCore::Link
                | CefTransitionCore::FormSubmit
                | CefTransitionCore::AutoBookmark => TransitionType::Link,
                _ => TransitionType::Other,
            }
        };
        commands.spawn((
            Operation::bundle("history.record").expect("history record kind is valid"),
            Name::new("Record history visit"),
            Order(next),
            CreatedAt(UnixMillis::now().0),
            metadata,
            transition,
            Recording,
        ));
        next = next.saturating_add(1);
    }
}

fn requested(
    mut events: MessageReader<vmux_ecs::event::RecordVisitRequest>,
    orders: Query<&Order, With<Recording>>,
    mut commands: Commands,
) {
    let mut next = 0;
    for order in &orders {
        next = next.max(order.0.saturating_add(1));
    }
    let now = UnixMillis::now().0;
    for event in events.read() {
        if event.url.is_empty() || VmuxRoute::parse(&event.url).is_some() {
            continue;
        }
        commands.spawn((
            Operation::bundle("history.record").expect("history record kind is valid"),
            Name::new("Record history visit"),
            Order(next),
            CreatedAt(now),
            PageMetadata {
                url: event.url.clone(),
                title: event.title.clone(),
                ..Default::default()
            },
            TransitionType::Typed,
            Recording,
        ));
        next = next.saturating_add(1);
    }
}

#[cfg(feature = "host")]
type ReadyPages = (
    Added<PageReady>,
    Without<PrewarmedPage>,
    Without<Url>,
    Without<Recording>,
);

#[cfg(feature = "host")]
type ClaimedPages = (
    With<PageReady>,
    Without<PrewarmedPage>,
    Without<Url>,
    Without<Recording>,
);

#[cfg(feature = "host")]
fn ready(
    pages: Query<(Entity, &PageMetadata), ReadyPages>,
    claimed_pages: Query<&PageMetadata, ClaimedPages>,
    mut claimed: RemovedComponents<PrewarmedPage>,
    orders: Query<&Order, With<Recording>>,
    mut commands: Commands,
) {
    let mut next = 0;
    for order in &orders {
        next = next.max(order.0.saturating_add(1));
    }
    let now = UnixMillis::now().0;
    let mut seen = std::collections::HashSet::new();
    let mut candidates: Vec<&PageMetadata> = Vec::new();
    for (entity, page) in &pages {
        if seen.insert(entity) {
            candidates.push(page);
        }
    }
    for entity in claimed.read() {
        if seen.insert(entity)
            && let Ok(page) = claimed_pages.get(entity)
        {
            candidates.push(page);
        }
    }
    for page in candidates {
        let Some(route) = VmuxRoute::parse(&page.url) else {
            continue;
        };
        if matches!(route.host(), "start" | "history" | "layout" | "command-bar") {
            continue;
        }
        commands.spawn((
            Operation::bundle("history.record").expect("history record kind is valid"),
            Name::new("Record history visit"),
            Order(next),
            CreatedAt(now),
            PageMetadata {
                url: page.url.clone(),
                title: page.title.clone(),
                ..Default::default()
            },
            TransitionType::Typed,
            Recording,
        ));
        next = next.saturating_add(1);
    }
}

#[derive(EntityEvent)]
struct RecordingRequested {
    entity: Entity,
}

fn record(
    recordings: Query<
        (Entity, &Order, &PageMetadata, &CreatedAt, &TransitionType),
        With<Recording>,
    >,
    mut commands: Commands,
) {
    let mut pending = Vec::new();
    for (entity, order, ..) in &recordings {
        pending.push((order.0, entity));
    }
    pending.sort_by_key(|(order, _)| *order);
    for (_, entity) in pending {
        commands.trigger(RecordingRequested { entity });
    }
}

type HistoryUrls<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut PageMetadata,
        &'static mut VisitCount,
        &'static mut LastVisitedAt,
    ),
    (With<Url>, Without<Recording>),
>;

fn apply(
    request: On<RecordingRequested>,
    mut recordings: Query<
        (
            &PageMetadata,
            &CreatedAt,
            &TransitionType,
            &mut OperationState,
        ),
        With<Recording>,
    >,
    mut urls: HistoryUrls,
    mut commands: Commands,
) {
    let operation = request.entity;
    let Ok((metadata, created, transition, mut state)) = recordings.get_mut(operation) else {
        commands.entity(operation).try_despawn();
        return;
    };
    if !matches!(*state, OperationState::Pending | OperationState::Running) {
        commands.entity(operation).despawn();
        return;
    }
    *state = OperationState::Running;
    let mut existing = None;
    for (entity, current, ..) in &urls {
        if current.url == metadata.url {
            existing = Some(entity);
            break;
        }
    }
    let url = match existing {
        Some(entity) => {
            let (_, mut current, mut count, mut last) = urls.get_mut(entity).unwrap();
            count.0 = count.0.saturating_add(1);
            last.0 = created.0;
            if !metadata.title.is_empty() && current.title != metadata.title {
                current.title.clone_from(&metadata.title);
            }
            if !metadata.icon.is_none() && current.icon != metadata.icon {
                current.icon.clone_from(&metadata.icon);
            }
            entity
        }
        None => commands
            .spawn((
                Url,
                moonshine_save::prelude::Save,
                metadata.clone(),
                VisitCount(1),
                LastVisitedAt(created.0),
                *created,
            ))
            .id(),
    };
    if *transition != TransitionType::BackForward {
        commands.spawn((
            Visit,
            moonshine_save::prelude::Save,
            *created,
            VisitedUrl(url),
            *transition,
        ));
    }
    commands.entity(operation).despawn();
}

#[cfg(all(test, feature = "host"))]
mod system_tests {
    use super::*;
    use bevy_ecs::message::Messages;

    use bevy_cef::core::prelude::{
        CefTransitionCore, CefTransitionQualifiers, WebviewCommittedNavigationEvent,
    };
    use vmux_ecs::PrimitivesPlugin;

    #[test]
    fn cancellation_after_an_earlier_visit_prevents_later_pending_writes() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            PrimitivesPlugin,
            HistorySpawnPlugin,
        ))
        .add_message::<WebviewCommittedNavigationEvent>()
        .add_observer(
            |_: On<Add<Visit>>, mut operations: Query<&mut OperationState, With<Recording>>| {
                for mut state in &mut operations {
                    if *state == OperationState::Pending {
                        *state = OperationState::Canceled;
                    }
                }
            },
        );
        for _ in 0..2 {
            app.world_mut()
                .write_message(vmux_ecs::event::RecordVisitRequest {
                    url: "https://example.com/canceled".into(),
                    title: "Canceled".into(),
                });
        }
        app.update();
        let counts: Vec<_> = app
            .world_mut()
            .query_filtered::<&VisitCount, With<Url>>()
            .iter(app.world())
            .map(|count| count.0)
            .collect();
        assert_eq!(counts, [1]);
        assert_eq!(
            app.world_mut().query::<&Visit>().iter(app.world()).count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query::<&Recording>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn same_update_recording_requests_share_one_url_and_keep_each_visit() {
        for source in 0..3 {
            let mut fixture = Fixture::new();
            for event in 0..2 {
                if source == 1 || source == 2 && event == 0 {
                    fixture.send(
                        "https://example.com/repeated",
                        CefTransitionCore::Link,
                        false,
                    );
                } else {
                    fixture
                        .app
                        .world_mut()
                        .write_message(vmux_ecs::event::RecordVisitRequest {
                            url: "https://example.com/repeated".into(),
                            title: "Repeated".into(),
                        });
                }
            }
            let app = &mut fixture.app;
            app.update();
            let urls: Vec<_> = app
                .world_mut()
                .query_filtered::<(Entity, &VisitCount), With<Url>>()
                .iter(app.world())
                .map(|(entity, count)| (entity, count.0))
                .collect();
            assert_eq!(urls.len(), 1);
            assert_eq!(urls[0].1, 2);
            let visits: Vec<_> = app
                .world_mut()
                .query_filtered::<&VisitedUrl, With<Visit>>()
                .iter(app.world())
                .map(|visited| visited.0)
                .collect();
            assert_eq!(visits, [urls[0].0, urls[0].0]);
        }
    }

    struct Fixture {
        app: App,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                PrimitivesPlugin,
                HistorySpawnPlugin,
            ))
            .add_message::<WebviewCommittedNavigationEvent>();
            Self { app }
        }

        fn send(&mut self, url: &str, transition: CefTransitionCore, forward_back: bool) {
            self.app
                .world_mut()
                .write_message(WebviewCommittedNavigationEvent {
                    at: std::time::Instant::now(),
                    webview: Entity::PLACEHOLDER,
                    url: url.into(),
                    is_main_frame: true,
                    navigation_epoch: None,
                    transition,
                    qualifiers: CefTransitionQualifiers {
                        forward_back,
                        ..Default::default()
                    },
                });
        }
    }

    #[test]
    fn first_visit_spawns_url_and_visit() {
        let mut fixture = Fixture::new();
        fixture.send("https://example.com", CefTransitionCore::Link, false);
        fixture.app.update();
        let urls = fixture
            .app
            .world_mut()
            .query::<&Url>()
            .iter(fixture.app.world())
            .count();
        let visits = fixture
            .app
            .world_mut()
            .query::<&Visit>()
            .iter(fixture.app.world())
            .count();
        assert_eq!(urls, 1);
        assert_eq!(visits, 1);
    }

    #[test]
    fn second_visit_same_url_increments_count() {
        let mut fixture = Fixture::new();
        fixture.send("https://example.com", CefTransitionCore::Link, false);
        fixture.app.update();
        fixture.send("https://example.com", CefTransitionCore::Link, false);
        fixture.app.update();
        let urls = fixture
            .app
            .world_mut()
            .query::<&Url>()
            .iter(fixture.app.world())
            .count();
        let visits = fixture
            .app
            .world_mut()
            .query::<&Visit>()
            .iter(fixture.app.world())
            .count();
        assert_eq!(urls, 1);
        assert_eq!(visits, 2);
        let count = fixture
            .app
            .world_mut()
            .query::<&VisitCount>()
            .iter(fixture.app.world())
            .next()
            .unwrap()
            .0;
        assert_eq!(count, 2);
    }

    #[test]
    fn back_forward_bumps_count_but_no_visit() {
        let mut fixture = Fixture::new();
        fixture.send("https://example.com", CefTransitionCore::Link, false);
        fixture.app.update();
        fixture.send("https://example.com", CefTransitionCore::Link, true);
        fixture.app.update();
        let visits = fixture
            .app
            .world_mut()
            .query::<&Visit>()
            .iter(fixture.app.world())
            .count();
        let count = fixture
            .app
            .world_mut()
            .query::<&VisitCount>()
            .iter(fixture.app.world())
            .next()
            .unwrap()
            .0;
        assert_eq!(visits, 1);
        assert_eq!(count, 2);
    }

    #[test]
    fn subframe_skipped() {
        let mut fixture = Fixture::new();
        let mut writer = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WebviewCommittedNavigationEvent>>();
        writer.write(WebviewCommittedNavigationEvent {
            at: std::time::Instant::now(),
            webview: Entity::PLACEHOLDER,
            url: "https://example.com".into(),
            is_main_frame: false,
            navigation_epoch: None,
            transition: CefTransitionCore::Link,
            qualifiers: CefTransitionQualifiers::default(),
        });
        fixture.app.update();
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&Visit>()
                .iter(fixture.app.world())
                .count(),
            0
        );
    }

    #[test]
    fn committed_vmux_navigation_is_skipped_for_page_ready_recording() {
        let mut fixture = Fixture::new();
        fixture.send("vmux://history", CefTransitionCore::Link, false);
        fixture.app.update();
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&Url>()
                .iter(fixture.app.world())
                .count(),
            0
        );
    }

    #[test]
    fn ready_vmux_page_is_recorded_but_history_shell_is_not() {
        let mut app = App::new();
        app.add_plugins(bevy_app::TaskPoolPlugin::default())
            .add_plugins(PrimitivesPlugin)
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_plugins(HistorySpawnPlugin);
        app.world_mut().spawn((
            PageMetadata {
                url: "vmux://team/".into(),
                title: "Team".into(),
                ..Default::default()
            },
            PageReady {},
        ));
        app.world_mut().spawn((
            PageMetadata {
                url: "vmux://history/".into(),
                title: "History".into(),
                ..Default::default()
            },
            PageReady {},
        ));

        app.update();

        let urls: Vec<_> = app
            .world_mut()
            .query::<(&Url, &PageMetadata)>()
            .iter(app.world())
            .map(|(_, metadata)| metadata.url.clone())
            .collect();
        assert_eq!(urls, ["vmux://team/"]);
        assert_eq!(
            app.world_mut().query::<&Visit>().iter(app.world()).count(),
            1
        );
    }

    #[test]
    fn record_request_spawns_url_with_title() {
        let mut app = App::new();
        app.add_plugins(bevy_app::TaskPoolPlugin::default())
            .add_plugins(PrimitivesPlugin)
            .add_message::<vmux_ecs::event::RecordVisitRequest>()
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_plugins(HistorySpawnPlugin);
        app.world_mut()
            .resource_mut::<Messages<vmux_ecs::event::RecordVisitRequest>>()
            .write(vmux_ecs::event::RecordVisitRequest {
                url: "file:///Users/me/main.rs".into(),
                title: "main.rs".into(),
            });
        app.update();
        let mut q = app.world_mut().query::<(&PageMetadata, &VisitCount)>();
        let (meta, count) = q.iter(app.world()).next().expect("url recorded");
        assert_eq!(meta.url, "file:///Users/me/main.rs");
        assert_eq!(meta.title, "main.rs");
        assert_eq!(count.0, 1);
    }
}
