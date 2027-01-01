use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::menu::{About, EventSender, MenuSet, Selected};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves declarative, typed application menus by deriving ECS menu entities and dispatching
// native or programmatic menu clicks as typed Selected<AppMenu> messages.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: Declarative Menu").into(),
        width: 720,
        height: 500,
        startup_page: Some(&MENU_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            MenuExamplePlugin,
        ))
        .run();
}

static MENU_PAGE: Page = Page {
    url: "app://primitive-declarative-menu/",
    component: MenuView,
    title: "Declarative Menu",
    permissions: &[
        MenuUiState::PERMISSION,
        TriggerMenuEvent::PERMISSION,
        ClearMenuLogEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct MenuExamplePlugin;

impl Plugin for MenuExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AppMenu::PLUGIN.with_about(About {
                name: Some("Studio".into()),
                version: Some("1.0.0".into()),
                ..Default::default()
            }),
            UiPlugin::<MenuUiState, (TriggerMenuEvent, ClearMenuLogEvent)>::default(),
        ))
        .init_resource::<MenuLog>()
        .add_observer(on_trigger_menu)
        .add_observer(on_clear_log)
        .add_systems(
            Update,
            (handle_menu.in_set(MenuSet::Dispatch), publish_state).chain(),
        );
    }
}

#[component]
fn MenuView() -> Element {
    let binding = use_ui_state::<MenuUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "#[app_menu] & MenuActionPlugin<AppMenu>" }
                p { class: "text-xs text-zinc-400",
                    "Trigger actions via EventSender below or directly from the native OS menu bar (Cmd+O / Cmd+N / Cmd+Q)."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 flex items-center justify-between",
                div { class: "text-xs text-zinc-400",
                    "Registered ECS menu items: ",
                    span { class: "font-mono text-zinc-100", "{state.registered_count}" }
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearMenuLogEvent {});
                    },
                    "Clear Log"
                }
            }
            div { class: "flex flex-wrap gap-2",
                for action in [
                    ("studio_new", "New File (Cmd+N)"),
                    ("studio_open", "Open... (Cmd+O)"),
                    ("studio_quit", "Quit Studio (Cmd+Q)"),
                ] {
                    button {
                        class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&TriggerMenuEvent {
                                action_id: action.0.into(),
                            });
                        },
                        "Send {action.1}"
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Selected<AppMenu> Dispatch Log" }
                if state.events.is_empty() {
                    p { class: "text-xs text-zinc-500", "Click a button or use the native menu bar to dispatch an AppMenu action." }
                } else {
                    ul { class: "space-y-1.5 text-xs font-mono text-emerald-300",
                        for line in state.events {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{line}" }
                        }
                    }
                }
            }
        }
    }
}

fn on_trigger_menu(trigger: On<UiEvent<TriggerMenuEvent>>, sender: Res<EventSender>) {
    sender.send(trigger.event().action_id.as_str());
}

fn on_clear_log(_trigger: On<UiEvent<ClearMenuLogEvent>>, mut log: ResMut<MenuLog>) {
    log.events.clear();
}

// Consumes typed Selected<AppMenu> messages inside MenuSet::Dispatch.
fn handle_menu(
    mut actions: MessageReader<Selected<AppMenu>>,
    items: Query<&AppMenu>,
    mut log: ResMut<MenuLog>,
) {
    let total = items.iter().count();
    for Selected(action) in actions.read() {
        log.events.push(format!(
            "Selected(AppMenu::{action:?}) — id={} (items={total})",
            <&str>::from(*action)
        ));
    }
}

fn publish_state(
    items: Query<&AppMenu>,
    log: Res<MenuLog>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<MenuUiState>,
) {
    writer.sync_all(
        pages,
        &MenuUiState {
            registered_count: items.iter().count() as u32,
            events: log.events.clone(),
        },
    );
}

#[vmux_app::menu::menu(standard_edit = "Edit")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppMenu {
    #[submenu("Studio")]
    #[predefined(about)]
    #[separator]
    #[item("Quit Studio", id = "studio_quit", accelerator = "super+q")]
    Quit,
    #[submenu("File")]
    #[item("New File", id = "studio_new", accelerator = "super+n")]
    NewFile,
    #[item("Open...", id = "studio_open", accelerator = "super+o")]
    Open,
}

#[derive(Resource, Default)]
struct MenuLog {
    events: Vec<String>,
}

#[ui_state(Default, Eq)]
struct MenuUiState {
    registered_count: u32,
    events: Vec<String>,
}

#[ui_event(Eq)]
struct TriggerMenuEvent {
    action_id: String,
}

#[ui_event(Eq)]
struct ClearMenuLogEvent {}
