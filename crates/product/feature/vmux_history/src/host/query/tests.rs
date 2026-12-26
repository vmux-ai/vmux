use super::*;
use bevy_cef::prelude::{BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration};

#[derive(Resource, Default)]
struct Published(Vec<crate::state::HistoryUiState>);

struct Fixture {
    app: App,
    page: Entity,
}

impl Fixture {
    fn new(limit: u32) -> Self {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::PrimitivesPlugin,
            super::super::state::StatePlugin,
            HistoryQueryPlugin,
        ));
        app.init_resource::<Published>().add_observer(
            |write: On<vmux_ecs::UiStateWrite<crate::state::HistoryUiState>>,
             mut output: ResMut<Published>| {
                output.0.push(
                    <crate::state::HistoryUiState as vmux_api::UiState>::from_updates(
                        None,
                        vec![write.event().update.clone()],
                    ),
                );
            },
        );
        let page = app
            .world_mut()
            .spawn((
                HistoryPageState {
                    limit,
                    ..Default::default()
                },
                PageMetadata {
                    url: "vmux://history/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().entity_mut(page).insert((
            BinIpcSurfaceGeneration(1),
            BinIpcNavigationRevision(1),
            BinIpcEpoch(1),
        ));
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: "vmux://history/",
            owns_subtree: false,
            permissions: &[<crate::state::HistoryUiState as vmux_api::BinEvent>::PERMISSION],
        });
        Self { app, page }
    }

    fn url(&mut self, url: &str, title: &str, count: u32, last: i64) -> Entity {
        self.app
            .world_mut()
            .spawn((
                Url,
                PageMetadata {
                    url: url.into(),
                    title: title.into(),
                    ..Default::default()
                },
                VisitCount(count),
                LastVisitedAt(last),
            ))
            .id()
    }

    fn visit(&mut self, url: Entity, created: i64) {
        self.app
            .world_mut()
            .spawn((Visit, CreatedAt(created), VisitedUrl(url)));
    }

    fn query(&mut self, query: &str) {
        self.app.world_mut().trigger(UiEvent {
            page: self.page,
            payload: HistoryQueryRequest {
                query: query.into(),
            },
        });
    }

    fn state(&mut self) -> crate::state::HistoryUiState {
        self.app.update();
        self.app
            .world()
            .resource::<Published>()
            .0
            .last()
            .unwrap()
            .clone()
    }
}

#[test]
fn canonical_visits_order_paginate_and_ignore_removed_urls() {
    let mut fixture = Fixture::new(2);
    let url = fixture.url("https://example.com", "Example", 3, 300);
    for time in [100, 300, 200] {
        fixture.visit(url, time);
    }
    let removed = fixture.url("https://removed.example", "Removed", 1, 400);
    fixture.visit(removed, 400);
    fixture.app.world_mut().despawn(removed);
    let state = fixture.state();
    assert_eq!(
        state
            .entries
            .iter()
            .map(|entry| entry.visit_created_at)
            .collect::<Vec<_>>(),
        [300, 200]
    );
    assert!(state.has_more);
    assert_eq!(state.total_count, 3);
    let feed = fixture
        .app
        .world()
        .get::<InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>>(fixture.page)
        .unwrap();
    assert!(feed.has_next);
    assert_eq!(feed.next_cursor, Some(2));
    assert_eq!(feed.total_hint, Some(3));
    assert_eq!(
        fixture.app.world().get::<QueryPhase>(fixture.page),
        Some(&QueryPhase::Ready)
    );

    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: HistoryLoadMoreRequest,
    });
    let state = fixture.state();
    assert_eq!(
        state
            .entries
            .iter()
            .map(|entry| entry.visit_created_at)
            .collect::<Vec<_>>(),
        [300, 200, 100]
    );
    assert!(!state.has_more);
    assert!(!state.loading_more);
    assert_eq!(state.total_count, 3);
}

#[test]
fn current_canonical_count_and_age_determine_query_ranking() {
    let mut fixture = Fixture::new(50);
    let now = vmux_ecs::UnixMillis::now().0;
    let older = fixture.url("git.old", "Old", 20, now - 100 * 3_600_000);
    let recent = fixture.url("git.recent", "Recent", 10, now);
    fixture.url("unrelated", "Other", 1000, now);
    fixture.query("git");
    let state = fixture.state();
    assert_eq!(
        state
            .entries
            .iter()
            .map(|entry| entry.url_entity_bits)
            .collect::<Vec<_>>(),
        [recent.to_bits(), older.to_bits()]
    );
    let sub = fixture
        .app
        .world()
        .get::<InfiniteQuerySubscription<HistoryFeed, Option<String>>>(fixture.page)
        .unwrap();
    assert_eq!(sub.key.as_deref(), Some("git"));
    fixture
        .app
        .world_mut()
        .get_mut::<VisitCount>(older)
        .unwrap()
        .0 = 100;
    fixture.query("git");
    let state = fixture.state();
    assert_eq!(state.entries[0].url_entity_bits, older.to_bits());
    assert_eq!(state.query, "git");
}

#[test]
fn prefix_match_outranks_substring_at_equal_frecency() {
    let mut fixture = Fixture::new(50);
    let now = vmux_ecs::UnixMillis::now().0;
    let substring = fixture.url("github.com", "GitHub", 10, now);
    let prefix = fixture.url("hub.example", "GitHub", 10, now);
    fixture.query("HUB");
    let state = fixture.state();
    assert_eq!(
        state
            .entries
            .iter()
            .map(|entry| entry.url_entity_bits)
            .collect::<Vec<_>>(),
        [prefix.to_bits(), substring.to_bits()]
    );
}

#[test]
fn deletion_refuses_non_history_entities_and_non_history_sources() {
    let mut fixture = Fixture::new(50);
    let protected = fixture
        .app
        .world_mut()
        .spawn(Name::new("unrelated state"))
        .id();
    let url = fixture.url("https://example.com", "Example", 1, 100);
    fixture.visit(url, 100);
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: HistorySelectRequest {
            url_entity_bits: Some(url.to_bits()),
        },
    });
    let selected_state = fixture.state();
    assert_eq!(selected_state.selected_url_bits, Some(url.to_bits()));

    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: HistoryDeleteRequest {
            url_entity_bits: protected.to_bits(),
        },
    });
    fixture.app.update();
    assert!(fixture.app.world().get_entity(protected).is_ok());
    let other = fixture
        .app
        .world_mut()
        .spawn(PageMetadata {
            url: "vmux://other/".into(),
            ..Default::default()
        })
        .id();
    fixture.app.world_mut().trigger(UiEvent {
        page: other,
        payload: HistoryDeleteRequest {
            url_entity_bits: url.to_bits(),
        },
    });
    fixture.app.update();
    assert!(fixture.app.world().get_entity(url).is_ok());
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: HistoryDeleteRequest {
            url_entity_bits: url.to_bits(),
        },
    });
    let state = fixture.state();
    assert!(fixture.app.world().get_entity(url).is_err());
    assert!(state.entries.is_empty());
    assert_eq!(state.selected_url_bits, None);
}

#[test]
fn url_metadata_icon_and_title_update_refreshes_open_history_page() {
    let mut fixture = Fixture::new(50);
    let url = fixture.url("https://en.wikipedia.org/wiki/Kyoto", "", 1, 100);
    fixture.visit(url, 100);
    let initial = fixture.state();
    assert_eq!(initial.entries.len(), 1);
    assert!(initial.entries[0].favicon_url.is_empty());

    let mut meta = fixture
        .app
        .world_mut()
        .get_mut::<PageMetadata>(url)
        .unwrap();
    meta.title = "Kyoto - Wikipedia".into();
    meta.icon =
        vmux_api::PageIcon::favicon("https://en.wikipedia.org/static/favicon/wikipedia.ico");

    let updated = fixture.state();
    assert_eq!(updated.entries[0].title, "Kyoto - Wikipedia");
    assert_eq!(
        updated.entries[0].favicon_url,
        "https://en.wikipedia.org/static/favicon/wikipedia.ico"
    );
}
