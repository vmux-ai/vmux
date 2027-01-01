use bevy_app::PostStartup;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::flex::{Direction, Val};
use vmux_app::menu::menu as app_menu;
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a split-pane window styled with the shared Tailwind stylesheet.
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let mut config = DesktopConfig {
        title: ("Vmux Split Workspace").into(),
        width: 1024,
        height: 640,
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if headless {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            LayoutPlugin::default(),
            WorkspaceDemoPlugin { headless },
        ))
        .run();
}

static LEFT_PANE_PAGE: Page = Page {
    url: "app://left/",
    component: LeftPaneView,
    title: "Left",
    ..Page::DEFAULT
};
static RIGHT_PANE_PAGE: Page = Page {
    url: "app://right/",
    component: RightPaneView,
    title: "Right",
    ..Page::DEFAULT
};

// Composes native menu shortcuts with ECS flex layout and pane focus.
struct WorkspaceDemoPlugin {
    headless: bool,
}

impl Plugin for WorkspaceDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkspaceMenuAction::PLUGIN);
        if !self.headless {
            app.add_plugins(NativeMenuPlugin);
        }
        app.add_systems(PostStartup, setup_workspace)
            .add_systems(Update, (handle_menu_actions, focus_selected_pane).chain());
    }
}

#[component]
fn LeftPaneView() -> Element {
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans flex flex-col items-center justify-center p-6 border-r border-zinc-800",
            h1 { class: "text-xl font-semibold tracking-tight", "Left Pane" }
            p { class: "mt-2 text-sm text-zinc-400", "Press Cmd+1 to focus this pane" }
        }
    }
}

#[component]
fn RightPaneView() -> Element {
    rsx! {
        div { class: "min-h-screen bg-zinc-900 text-zinc-100 font-sans flex flex-col items-center justify-center p-6",
            h1 { class: "text-xl font-semibold tracking-tight", "Right Pane" }
            p { class: "mt-2 text-sm text-zinc-400", "Press Cmd+2 to focus this pane" }
        }
    }
}

#[derive(Component)]
struct WorkspaceRoot;

// Spawns a side-by-side flex container hosting two independent pages.
fn setup_workspace(windows: Query<Entity, With<HostWindow>>, mut commands: Commands) {
    let Ok(window) = windows.single() else {
        return;
    };
    let left_page = commands
        .spawn((
            HostedPage::from(&LEFT_PANE_PAGE),
            Node {
                flex_grow: 1.0,
                height: Val::Percent(100.0),
                ..Default::default()
            },
        ))
        .id();
    let right_page = commands
        .spawn((
            HostedPage::from(&RIGHT_PANE_PAGE),
            Node {
                flex_grow: 1.0,
                height: Val::Percent(100.0),
                ..Default::default()
            },
        ))
        .id();
    commands.spawn((
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: Direction::Row,
            ..Default::default()
        },
        Viewport(window),
        ChildOf(window),
        Children::spawn(WithRelated::new([left_page, right_page])),
    ));
    commands.queue(vmux_app::page::AttachHostedPage {
        entity: left_page,
        page: &LEFT_PANE_PAGE,
    });
    commands.queue(vmux_app::page::AttachHostedPage {
        entity: right_page,
        page: &RIGHT_PANE_PAGE,
    });
    let left = commands.spawn((Pane, LeftPane, PanePage(left_page))).id();
    let root = commands
        .spawn((
            Name::new("Workspace"),
            WorkspaceRoot,
            Children::spawn((
                WithOneRelated(left),
                Spawn((Pane, RightPane, PanePage(right_page))),
            )),
        ))
        .id();
    commands.write_message(PaneSelectRequest { root, pane: left });
}

// Translates menu item selections into pane selection requests.
fn handle_menu_actions(
    mut selected: MessageReader<MenuActionSelected<WorkspaceMenuAction>>,
    items: Query<&WorkspaceMenuAction>,
    roots: Query<Entity, With<WorkspaceRoot>>,
    left: Query<Entity, With<LeftPane>>,
    right: Query<Entity, With<RightPane>>,
    mut requests: MessageWriter<PaneSelectRequest>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    if items.is_empty() {
        return;
    }
    for MenuActionSelected(action) in selected.read() {
        match action {
            WorkspaceMenuAction::FocusLeft => {
                if let Ok(pane) = left.single() {
                    requests.write(PaneSelectRequest { root, pane });
                }
            }
            WorkspaceMenuAction::FocusRight => {
                if let Ok(pane) = right.single() {
                    requests.write(PaneSelectRequest { root, pane });
                }
            }
        }
    }
}

// Moves native webview focus whenever the active pane changes.
fn focus_selected_pane(
    mut changes: MessageReader<PaneSelectionChanged>,
    panes: Query<&PanePage>,
    mut commands: Commands,
) {
    for change in changes.read() {
        if let Ok(pane_page) = panes.get(change.pane) {
            commands.trigger(PageFocusRequest { page: pane_page.0 });
        }
    }
}

#[app_menu]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceMenuAction {
    #[submenu("Workspace")]
    #[item("Focus Left Pane", id = "focus_left", accelerator = "super+1")]
    FocusLeft,
    #[item("Focus Right Pane", id = "focus_right", accelerator = "super+2")]
    FocusRight,
}

#[derive(Component)]
struct LeftPane;

#[derive(Component)]
struct RightPane;

#[derive(Component)]
struct PanePage(Entity);
