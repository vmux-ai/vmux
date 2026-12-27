use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::bookmark::BookmarkStateEvent;
use vmux_contract::event::team::{TeamMemberRow, TeamUiState};
use vmux_contract::page::AddressContribution;
use vmux_ecs::PageMetadata;
use vmux_feature::manifest::FeatureManifest;

use crate::cef::{Browser, LayoutCef};
use crate::event::{
    HeaderState, PaneNode, PaneTreeState, StackNavigationState, StackNode, StackRevealTarget,
    StackRow, TabListState, TabRow,
};

use super::super::header::{HeaderBuilds, HeaderProjection};
use super::super::side_sheet::SideSheetProjection;
use super::super::tab_strip::{TabListProjection, TabStripProjection};
use super::super::{
    BookmarkProjection, BookmarkUiProjection, LayoutUiProjectionPlugin, PaneTreeProjection,
    SpacesProjection,
};

struct HeaderPages {
    app: App,
    layout: Entity,
    stack: Entity,
    first: Entity,
    second: Entity,
}

impl HeaderPages {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(LayoutUiProjectionPlugin)
            .init_resource::<HeaderBuilds>();
        let layout = app.world_mut().spawn(LayoutCef).id();
        let stack = app.world_mut().spawn_empty().id();
        let mut pages = Self {
            app,
            layout,
            stack,
            first: Entity::PLACEHOLDER,
            second: Entity::PLACEHOLDER,
        };
        pages.first = pages.add("First");
        pages.second = pages.add("Second");
        pages
            .app
            .world_mut()
            .spawn(crate::active_pane::LocalActiveStackBundle::from(
                crate::active_pane::ActiveStack {
                    stack: Some(stack),
                    ..Default::default()
                },
            ));
        pages.show(pages.first);
        pages.app.update();
        pages
    }

    fn add(&mut self, label: &str) -> Entity {
        let metadata = PageMetadata {
            url: "vmux://sessions/example".into(),
            ..Default::default()
        };
        let page = self
            .app
            .world_mut()
            .spawn((Browser, metadata.clone(), ChildOf(self.stack)))
            .id();
        self.app
            .world_mut()
            .entity_mut(page)
            .insert(AddressContribution(vmux_api::address::PageAddress {
                owner: page.to_bits(),
                url: metadata.url,
                current: vmux_api::address::AddressOption {
                    label: label.into(),
                    ..Default::default()
                },
                ..Default::default()
            }));
        page
    }

    fn show(&mut self, page: Entity) {
        let metadata = self.app.world().get::<PageMetadata>(page).unwrap().clone();
        self.app
            .world_mut()
            .entity_mut(self.stack)
            .insert(crate::page_slot::Current {
                surface: Some(page),
                metadata,
            });
    }

    fn address(&self) -> Option<&vmux_api::address::PageAddress> {
        self.app
            .world()
            .get::<HeaderProjection>(self.layout)
            .unwrap()
            .0
            .address
            .as_ref()
    }

    fn builds(&self) -> u32 {
        self.app.world().resource::<HeaderBuilds>().0
    }
}

#[derive(Component)]
struct UnrelatedScrollState;

#[test]
fn scrolling_does_not_rebuild_stable_header_choices_but_page_changes_do() {
    let mut pages = HeaderPages::new();
    assert_eq!(pages.address().unwrap().current.label, "First");
    let builds = pages.builds();
    pages
        .app
        .world_mut()
        .spawn((Name::new("Viewed"), UnrelatedScrollState));
    pages.app.update();
    pages.app.update();
    assert_eq!(pages.builds(), builds);
    pages.show(pages.second);
    pages.app.update();
    assert_eq!(pages.address().unwrap().current.label, "Second");
    assert_eq!(pages.builds(), builds + 1);
    pages
        .app
        .world_mut()
        .get_mut::<AddressContribution>(pages.second)
        .unwrap()
        .0
        .current
        .label = "Renamed".into();
    pages.app.update();
    assert_eq!(pages.address().unwrap().current.label, "Renamed");
    pages
        .app
        .world_mut()
        .entity_mut(pages.second)
        .remove::<AddressContribution>();
    pages.app.update();
    assert!(pages.address().is_none());
}

#[test]
fn header_catalog_changes_and_removals_invalidate_the_cached_choices() {
    let mut pages = HeaderPages::new();
    let catalog = pages
        .app
        .world_mut()
        .spawn(FeatureManifest::parse(
            r#"(pages: [
            (url: "vmux://tools/", title: "Tools", icon: "Toolbox", bookmark: Some(1)),
        ])"#,
        ))
        .id();
    pages.app.update();
    assert_eq!(pages.address().unwrap().views[0].label, "Tools");
    pages
        .app
        .world_mut()
        .entity_mut(catalog)
        .remove::<FeatureManifest>();
    pages.app.update();
    assert!(pages.address().unwrap().views.is_empty());
}

#[test]
fn header_choices_use_current_context_and_preserve_authored_views() {
    let mut pages = HeaderPages::new();
    pages.app.world_mut().spawn(FeatureManifest::parse(
        r#"(pages: [
                (url: "vmux://start/", title: "Start", title_message_id: "start-title", bookmark: Some(1)),
                (url: "git://", title: "Git", bookmark: Some(2)),
            ])"#,
    ));
    let repository = vmux_api::address::AddressOption {
        label: "Repository".into(),
        intent: Some(vmux_api::address::AddressIntent::Navigate {
            url: "git:///repo".into(),
        }),
        ..Default::default()
    };
    let extra = vmux_api::address::AddressOption {
        label: "History".into(),
        intent: Some(vmux_api::address::AddressIntent::Navigate {
            url: "vmux://history/".into(),
        }),
        ..Default::default()
    };
    pages
        .app
        .world_mut()
        .get_mut::<AddressContribution>(pages.first)
        .unwrap()
        .0
        .contextual = vec![repository.clone(), repository.clone(), extra.clone()];
    pages.app.update();
    let choices = &pages.address().unwrap().views;
    assert_eq!(
        choices
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        ["Start", "Repository", "History"]
    );
    assert_eq!(choices[0].label_key, "start-title");
    assert_eq!(choices[1], repository);
    pages
        .app
        .world_mut()
        .get_mut::<AddressContribution>(pages.first)
        .unwrap()
        .0
        .views = vec![extra.clone()];
    pages.app.update();
    assert_eq!(pages.address().unwrap().views, [extra]);
}

#[test]
fn stable_sources_project_when_layout_cef_attaches() {
    let mut app = App::new();
    app.add_plugins(LayoutUiProjectionPlugin);
    let entity = app
        .world_mut()
        .spawn((
            TabListProjection(TabListState::default()),
            PaneTreeProjection(PaneTreeState::default()),
            SpacesProjection(vmux_contract::event::space::SpacesListEvent::default()),
            BookmarkProjection(BookmarkStateEvent::default()),
        ))
        .id();

    app.update();
    assert!(app.world().get::<TabStripProjection>(entity).is_none());
    assert!(app.world().get::<SideSheetProjection>(entity).is_none());
    assert!(app.world().get::<BookmarkUiProjection>(entity).is_none());

    app.world_mut().entity_mut(entity).insert(LayoutCef);
    app.update();

    assert!(app.world().get::<HeaderProjection>(entity).is_some());
    assert!(app.world().get::<TabStripProjection>(entity).is_some());
    assert!(app.world().get::<SideSheetProjection>(entity).is_some());
    assert!(app.world().get::<BookmarkUiProjection>(entity).is_some());
}

#[test]
fn tab_strip_projection_resolves_render_state_before_ui_delivery() {
    let tabs = TabListState {
        tabs: vec![TabRow {
            id: "tab-1".into(),
            name: "Workspace".into(),
            is_active: true,
            bg_color: None,
            title: String::new(),
            url: "vmux://terminal/".into(),
            icon: Default::default(),
            is_done_unseen: false,
            has_activity_unseen: false,
            has_silence_unseen: false,
            has_bell_unseen: false,
        }],
    };
    let header = HeaderState {
        active: Some(StackRow {
            title: "Terminal".into(),
            url: "vmux://terminal/".into(),
            icon: Default::default(),
            is_active: true,
            bg_color: Some("#123456".into()),
            address: Default::default(),
        }),
        ..Default::default()
    };

    let projection = TabStripProjection::from_sources(&tabs, Some(&header));

    assert_eq!(projection.0.order, vec!["tab-1".to_string()]);
    assert_eq!(projection.0.drag_region_revision, "tab-1");
    assert_eq!(projection.0.tabs[0].display_title, "Workspace");
    assert_eq!(projection.0.tabs[0].metadata.title, "Workspace");
    assert_eq!(
        projection.0.tabs[0].tab.bg_color.as_deref(),
        Some("#123456")
    );
}

#[test]
fn header_projection_contains_render_ready_team_rows() {
    let user = TeamMemberRow {
        id: "user".into(),
        name: "You".into(),
        is_user: true,
        ..Default::default()
    };
    let agent = TeamMemberRow {
        id: "agent".into(),
        name: "Codex".into(),
        ..Default::default()
    };
    let state = HeaderState::from_projections(
        &StackNavigationState::default(),
        &BookmarkStateEvent::default(),
        &TeamUiState {
            members: vec![user.clone(), agent.clone()],
            ..Default::default()
        },
    );

    assert_eq!(state.user, Some(user));
    assert_eq!(state.agents, vec![agent]);
}

#[test]
fn side_sheet_projection_resolves_active_rows_before_ui_delivery() {
    let panes = PaneTreeState {
        panes: vec![
            PaneNode {
                id: 1,
                is_active: false,
                collapsed: false,
                bookmarks_expanded: false,
                stacks: vec![StackNode {
                    id: 11,
                    agent_id: None,
                    title: "Fallback".into(),
                    url: "vmux://fallback/".into(),
                    icon: Default::default(),
                    is_active: true,
                    is_loading: false,
                    is_dirty: false,
                    bg_color: None,
                }],
            },
            PaneNode {
                id: 2,
                is_active: true,
                collapsed: true,
                bookmarks_expanded: true,
                stacks: vec![
                    StackNode {
                        id: 21,
                        agent_id: None,
                        title: "New Stack".into(),
                        url: String::new(),
                        icon: Default::default(),
                        is_active: false,
                        is_loading: false,
                        is_dirty: false,
                        bg_color: None,
                    },
                    StackNode {
                        id: 22,
                        agent_id: None,
                        title: "Active".into(),
                        url: "vmux://active/".into(),
                        icon: Default::default(),
                        is_active: true,
                        is_loading: true,
                        is_dirty: false,
                        bg_color: None,
                    },
                ],
            },
        ],
    };
    let spaces = vmux_contract::event::space::SpacesListEvent {
        spaces: vec![
            vmux_contract::event::space::SpaceRow {
                id: "inactive".into(),
                ..Default::default()
            },
            vmux_contract::event::space::SpaceRow {
                id: "active".into(),
                is_active: true,
                ..Default::default()
            },
        ],
        selected: 1,
    };

    let projection = SideSheetProjection::from_sources(&panes, &spaces, None);
    let state = &projection.state;

    assert_eq!(
        state.active_space.as_ref().map(|space| space.id.as_str()),
        Some("active")
    );
    assert_eq!(state.active_pane.as_ref().map(|pane| pane.id), Some(2));
    assert_eq!(state.active_page.as_ref().map(|page| page.id), Some(22));
    assert_eq!(state.panes.len(), 2);
    assert_eq!(state.panes[1].stacks.len(), 1);
    assert!(state.panes[1].any_loading);
    assert_eq!(
        state.panes[1]
            .collapsed_stack
            .as_ref()
            .map(|stack| stack.id),
        Some(22)
    );
    assert_eq!(
        state.reveal,
        Some(StackRevealTarget {
            pane_id: 2,
            stack_id: 22,
            revision: 1,
        })
    );

    let unchanged = SideSheetProjection::from_sources(&panes, &spaces, Some(&projection));
    assert_eq!(unchanged.state.reveal.as_ref().unwrap().revision, 1);

    let mut changed_panes = panes;
    changed_panes.panes[0].is_active = true;
    changed_panes.panes[1].is_active = false;
    let changed = SideSheetProjection::from_sources(&changed_panes, &spaces, Some(&unchanged));
    assert_eq!(changed.state.reveal.as_ref().unwrap().revision, 2);
}

#[test]
fn side_sheet_keeps_the_visible_page_while_a_new_stack_is_pending() {
    let spaces = vmux_contract::event::space::SpacesListEvent::default();
    let visible = StackNode {
        id: 11,
        agent_id: None,
        title: "Visible".into(),
        url: "vmux://sessions/visible".into(),
        icon: Default::default(),
        is_active: true,
        is_loading: false,
        is_dirty: false,
        bg_color: None,
    };
    let initial = PaneTreeState {
        panes: vec![PaneNode {
            id: 1,
            is_active: true,
            collapsed: false,
            bookmarks_expanded: true,
            stacks: vec![visible.clone()],
        }],
    };
    let current = SideSheetProjection::from_sources(&initial, &spaces, None);
    let pending = PaneTreeState {
        panes: vec![PaneNode {
            id: 1,
            is_active: true,
            collapsed: false,
            bookmarks_expanded: true,
            stacks: vec![
                StackNode {
                    is_active: false,
                    ..visible
                },
                StackNode {
                    id: 12,
                    agent_id: None,
                    title: "New Stack".into(),
                    url: String::new(),
                    icon: Default::default(),
                    is_active: true,
                    is_loading: true,
                    is_dirty: false,
                    bg_color: None,
                },
            ],
        }],
    };

    let projection = SideSheetProjection::from_sources(&pending, &spaces, Some(&current));

    assert_eq!(projection.state.active_page.map(|page| page.id), Some(11));
}

#[test]
fn side_sheet_loading_follows_the_selected_page() {
    let spaces = vmux_contract::event::space::SpacesListEvent::default();
    let inactive = StackNode {
        id: 11,
        agent_id: None,
        title: "Start".to_string(),
        url: "vmux://start/".to_string(),
        icon: Default::default(),
        is_active: false,
        is_loading: true,
        is_dirty: false,
        bg_color: None,
    };
    let mut selected = inactive.clone();
    selected.id = 12;
    selected.url = "git://repository".to_string();
    selected.is_active = true;
    selected.is_loading = false;
    let mut panes = PaneTreeState {
        panes: vec![PaneNode {
            id: 1,
            is_active: true,
            collapsed: false,
            bookmarks_expanded: false,
            stacks: vec![inactive, selected],
        }],
    };
    let ready = SideSheetProjection::from_sources(&panes, &spaces, None);
    assert!(!ready.state.panes[0].any_loading);

    panes.panes[0].stacks[1].is_loading = true;
    let loading = SideSheetProjection::from_sources(&panes, &spaces, Some(&ready));
    assert!(loading.state.panes[0].any_loading);
}
