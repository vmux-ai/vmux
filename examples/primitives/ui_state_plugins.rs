use bevy_ecs::prelude::*;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_sdk::prelude::*;
use vmux_sdk::widgets::*;

fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitives: Toast & Tabs").into(),
        width: 760,
        height: 520,
        startup_page: Some(&PLUGINS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            ToastPlugin,
            TabsPlugin,
            UiStatePluginsExamplePlugin,
        ))
        .run();
}

static PLUGINS_PAGE: Page = Page { url: "app://primitive-ui-state-plugins/", component: PluginsDemoView, title: "ECS UI State Plugins", permissions: vmux_page::ContractBinding::<PluginsDemoUiState, (PushToastEvent, SwitchTabEvent)>::PERMISSIONS, contract: vmux_page::ContractBinding::<PluginsDemoUiState, (PushToastEvent, SwitchTabEvent)>::INSTALL, ..Page::DEFAULT };

struct UiStatePluginsExamplePlugin;

impl Plugin for UiStatePluginsExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, seed_tabs)
            .add_observer(on_push_toast)
            .add_observer(on_switch_tab)
            .add_systems(
                Update,
                publish_state
                    .after(ToastSet::Expire)
                    .after(TabsSet::Reorder),
            );
    }
}

fn seed_tabs(mut open_tabs: MessageWriter<TabOpenRequest>) {
    for (id, label, activate) in [("overview", "Overview", true), ("logs", "Logs", false)] {
        open_tabs.write(TabOpenRequest {
            id: id.into(),
            label: label.into(),
            closable: false,
            badge: None,
            activate,
        });
    }
}

fn on_push_toast(trigger: On<UiEvent<PushToastEvent>>, mut push: MessageWriter<ToastPushRequest>) {
    push.write(ToastPushRequest {
        id: None,
        title: trigger.event().payload.title.clone(),
        detail: Some("Managed by vmux_ui::widgets::ToastPlugin".into()),
        tone: ToastTone::Success,
        action_label: None,
        ttl_ms: Some(4_000),
    });
}

fn on_switch_tab(
    trigger: On<UiEvent<SwitchTabEvent>>,
    mut activate: MessageWriter<TabActivateRequest>,
) {
    activate.write(TabActivateRequest {
        id: trigger.event().payload.id.clone(),
    });
}

fn publish_state(
    tabs: Query<(&TabEntry, Has<vmux_sdk::ecs::Active>)>,
    toasts: Query<&ToastEntry>,
    pages: Query<Entity, With<HostedPage>>,
    mut writer: UiStateWriter<PluginsDemoUiState>,
) {
    let active_tab = tabs
        .iter()
        .find(|(_, active)| *active)
        .map(|(tab, _)| tab.id.clone())
        .unwrap_or_default();
    let toast_titles: Vec<String> = toasts.iter().map(|t| t.title.clone()).collect();
    let snapshot = PluginsDemoUiState {
        active_tab,
        toast_titles,
    };
    for page in &pages {
        writer.push(page, snapshot.clone());
    }
}

#[component]
fn PluginsDemoView() -> Element {
    let state = use_ui_state::<PluginsDemoUiState>().state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 p-6 font-sans text-zinc-100 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "ToastPlugin + TabsPlugin" }
            div { class: "flex gap-2",
                for id in ["overview", "logs"] {
                    button {
                        key: "{id}",
                        class: "rounded-md bg-zinc-800 px-3 py-1.5 text-xs hover:bg-zinc-700",
                        onclick: move |_| {
                            let _ = send_ui_event(&SwitchTabEvent { id: id.into() });
                        },
                        "{id}"
                    }
                }
                button {
                    class: "rounded-md bg-blue-600 px-3 py-1.5 text-xs hover:bg-blue-500",
                    onclick: move |_| {
                        let _ = send_ui_event(&PushToastEvent { title: "Saved in ECS".into() });
                    },
                    "Push Toast"
                }
            }
            p { class: "font-mono text-xs text-zinc-400", "Active tab: {state.active_tab}" }
            div { class: "space-y-1 text-xs",
                for (idx, title) in state.toast_titles.into_iter().enumerate() {
                    div { key: "toast-{idx}", class: "rounded bg-zinc-900 px-3 py-2", "{title}" }
                }
            }
        }
    }
}

#[ui_state(Default, Eq)]
struct PluginsDemoUiState {
    active_tab: String,
    toast_titles: Vec<String>,
}

#[ui_event(Eq)]
struct PushToastEvent {
    title: String,
}

#[ui_event(Eq)]
struct SwitchTabEvent {
    id: String,
}
