use bevy_ecs::message::Messages;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::command_bar::SwitchTabRequest;
use vmux_cef::prelude::HostWindow;
use vmux_contract::launcher::{HostsLauncher, StackInPaneChosen};
use vmux_contract::layout::LayoutContractPlugin;
use vmux_ecs::{Active, LastActivatedAt, PageOpenRequest, UiEvent};
use vmux_flex::prelude::{Node, Val};
use vmux_manifest::command::CommandInvocation;
use vmux_manifest::settings::{SettingsSaveRequest, SettingsSection};

use super::header::HeaderCommandPlugin;
use super::side_sheet::SideSheetCommandPlugin;
use super::*;
use crate::event::{
    HeaderAddressFocusRequest, HeaderBackRequest, HeaderForwardRequest, HeaderReloadRequest,
    HeaderStopRequest, SideSheetResizeEvent, SideSheetSectionRequest,
    SideSheetStackActivateRequest, SideSheetStackCloseRequest,
};
use crate::pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection};
use crate::settings::LayoutSettings;
use crate::side_sheet::{SideSheet, SideSheetPosition, SideSheetSectionsExpanded};
use crate::space::{CurrentSpace, Space, SpaceHierarchy, SpaceId};
use crate::stack::{CloseStackReason, CloseStackRequest, OpenRequest, StackBundle};
use crate::tab::Tab;
use crate::window::WindowHost;

#[test]
fn selecting_existing_stack_tidies_launcher_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutRequestPlugin,
    ))
    .add_message::<StackInPaneChosen>()
    .add_message::<CloseStackRequest>();
    let pane = app.world_mut().spawn(PaneBundle::default()).id();
    let launcher = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
    app.world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)));
    let webview = app
        .world_mut()
        .spawn((HostsLauncher, ChildOf(launcher)))
        .id();

    app.world_mut().trigger(UiEvent::<SwitchTabRequest> {
        page: webview,
        payload: SwitchTabRequest {
            pane: pane.to_bits(),
            index: 1,
        },
    });

    let requests = app
        .world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].stack, launcher);
    assert_eq!(requests[0].reason, CloseStackReason::Tidying);
}

#[test]
fn header_buttons_emit_browser_and_command_bar_invocations() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        HeaderCommandPlugin,
    ))
    .add_message::<CommandInvocation>();

    let page = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(UiEvent {
        page,
        payload: HeaderBackRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: HeaderForwardRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: HeaderReloadRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: HeaderStopRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: HeaderAddressFocusRequest,
    });

    let ids: Vec<String> = app
        .world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .drain()
        .map(|invocation| invocation.id)
        .collect();
    assert_eq!(
        ids,
        [
            "browser_prev_page",
            "browser_next_page",
            "browser_reload",
            "browser_stop",
            "command_bar_edit_page",
        ]
    );
}

#[test]
fn sidebar_selection_advances_the_entire_restored_ancestry() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::PrimitivesPlugin,
        SideSheetCommandPlugin,
    ));
    let restored = LastActivatedAt(LastActivatedAt(vmux_ecs::UnixMillis::now().0).0 + 5_000);
    let window = app.world_mut().spawn_empty().id();
    let root = app
        .world_mut()
        .spawn((HostWindow(window), WindowHost(window), restored))
        .id();
    let space = app
        .world_mut()
        .spawn((Space, CurrentSpace, Active, restored, ChildOf(root)))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), Active, restored, ChildOf(space)))
        .id();
    let branch = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            restored,
            ChildOf(tab),
        ))
        .id();
    let leaf = app
        .world_mut()
        .spawn((Pane, restored, ChildOf(branch)))
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), restored, ChildOf(leaf)))
        .id();
    let view = app.world_mut().spawn(ChildOf(root)).id();
    app.world_mut().trigger(UiEvent {
        page: view,
        payload: SideSheetStackActivateRequest {
            pane_id: leaf.to_bits(),
            stack_id: stack.to_bits(),
        },
    });
    app.update();
    let selected = app.world().get::<LastActivatedAt>(stack).unwrap().0;
    assert!(selected > restored.0);
    for entity in [root, space, tab, branch, leaf] {
        assert_eq!(
            app.world().get::<LastActivatedAt>(entity).unwrap().0,
            selected
        );
    }
}

#[test]
fn the_side_sheet_close_button_names_the_stack_it_sits_on() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
        SideSheetCommandPlugin,
    ))
    .add_message::<OpenRequest>()
    .add_message::<PageOpenRequest>();

    let pane = app.world_mut().spawn(Pane).id();
    let middle = app
        .world_mut()
        .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let active = app
        .world_mut()
        .spawn((StackBundle::default(), LastActivatedAt(2), ChildOf(pane)))
        .id();
    let mut cursor = app
        .world()
        .resource::<Messages<CloseStackRequest>>()
        .get_cursor();

    app.world_mut()
        .trigger(UiEvent::<SideSheetStackCloseRequest> {
            page: Entity::PLACEHOLDER,
            payload: SideSheetStackCloseRequest {
                pane_id: pane.to_bits(),
                stack_id: middle.to_bits(),
            },
        });
    app.world_mut().flush();

    let requests = app.world().resource::<Messages<CloseStackRequest>>();
    let closed: Vec<Entity> = cursor.read(requests).map(|request| request.stack).collect();
    assert_eq!(closed, vec![middle]);
    assert_eq!(app.world().get::<LastActivatedAt>(active).unwrap().0, 2);
}

#[test]
fn side_sheet_resize_is_live_but_saved_only_when_settled() {
    let mut settings = LayoutSettings::default();
    settings.side_sheet.width = 220.0;
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        SideSheetCommandPlugin,
    ))
    .add_message::<SettingsSaveRequest>();
    app.world_mut().spawn(settings);
    let sheet = app
        .world_mut()
        .spawn((SideSheet, SideSheetPosition::Left, Node::default()))
        .id();
    let mut saves = app
        .world()
        .resource::<Messages<SettingsSaveRequest>>()
        .get_cursor();

    app.world_mut().trigger(UiEvent::<SideSheetResizeEvent> {
        page: Entity::PLACEHOLDER,
        payload: SideSheetResizeEvent {
            width: 320.0,
            settled: false,
        },
    });
    app.world_mut().flush();

    assert_eq!(
        app.world().get::<Node>(sheet).unwrap().width,
        Val::Px(320.0)
    );
    assert_eq!(
        <LayoutSettings as SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .side_sheet
            .width,
        220.0
    );
    assert_eq!(
        saves
            .read(app.world().resource::<Messages<SettingsSaveRequest>>())
            .count(),
        0,
    );

    app.world_mut().trigger(UiEvent::<SideSheetResizeEvent> {
        page: Entity::PLACEHOLDER,
        payload: SideSheetResizeEvent {
            width: 320.0,
            settled: true,
        },
    });
    app.world_mut().flush();

    assert_eq!(
        <LayoutSettings as SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .side_sheet
            .width,
        320.0
    );
    assert_eq!(
        saves
            .read(app.world().resource::<Messages<SettingsSaveRequest>>())
            .count(),
        1,
    );
}

struct SideSheetSpaces {
    app: App,
    pane_in_first_tab: Entity,
    second_tab: Entity,
    tab_in_other_space: Entity,
}

impl SideSheetSpaces {
    fn start() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutContractPlugin,
            SideSheetCommandPlugin,
        ))
        .add_message::<OpenRequest>()
        .add_message::<PageOpenRequest>();

        let space = app
            .world_mut()
            .spawn((Space, SpaceId("work".to_string()), Active))
            .id();
        let first_tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let pane_in_first_tab = app.world_mut().spawn((Pane, ChildOf(first_tab))).id();
        app.world_mut()
            .spawn((StackBundle::default(), ChildOf(pane_in_first_tab)));
        let second_tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let other_space = app
            .world_mut()
            .spawn((Space, SpaceId("play".to_string())))
            .id();
        let tab_in_other_space = app
            .world_mut()
            .spawn((Tab::default(), ChildOf(other_space)))
            .id();

        Self {
            app,
            pane_in_first_tab,
            second_tab,
            tab_in_other_space,
        }
    }

    fn set(&mut self, section: &str, expanded: bool) {
        self.app
            .world_mut()
            .trigger(UiEvent::<SideSheetSectionRequest> {
                page: Entity::PLACEHOLDER,
                payload: SideSheetSectionRequest {
                    pane_id: self.pane_in_first_tab.to_bits(),
                    path: section.to_string(),
                    expanded,
                },
            });
        self.app.world_mut().flush();
    }

    fn sections_under(&mut self, entity: Entity) -> SideSheetSectionsExpanded {
        self.app
            .world_mut()
            .run_system_once(
                move |spaces: SpaceHierarchy,
                      expanded: Query<&SideSheetSectionsExpanded, With<Space>>| {
                    spaces
                        .get(entity)
                        .and_then(|space| expanded.get(space).ok())
                        .copied()
                        .unwrap_or_default()
                },
            )
            .expect("the reader runs")
    }
}

#[test]
fn files_start_closed_and_stay_expanded_across_pages() {
    let mut spaces = SideSheetSpaces::start();
    let first_pane = spaces.pane_in_first_tab;
    assert!(!spaces.sections_under(first_pane).projects);
    spaces.set("projects", true);

    let second_tab = spaces.second_tab;
    assert!(spaces.sections_under(second_tab).projects);
}

#[test]
fn expanding_a_card_leaves_the_other_spaces_alone() {
    let mut spaces = SideSheetSpaces::start();
    spaces.set("projects", true);

    let elsewhere = spaces.tab_in_other_space;
    assert!(!spaces.sections_under(elsewhere).projects);
}

#[test]
fn bookmarks_start_open_and_keep_the_closed_choice_across_tabs() {
    let mut spaces = SideSheetSpaces::start();
    let first_pane = spaces.pane_in_first_tab;
    assert!(spaces.sections_under(first_pane).bookmarks);
    spaces.set("bookmarks", false);
    let second_tab = spaces.second_tab;
    assert!(!spaces.sections_under(second_tab).bookmarks);
    let elsewhere = spaces.tab_in_other_space;
    assert!(spaces.sections_under(elsewhere).bookmarks);
    spaces.set("bookmarks", true);
    assert!(spaces.sections_under(second_tab).bookmarks);
}
