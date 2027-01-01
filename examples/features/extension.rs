use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_api::extension::{ExtPinRequest, ExtToggleRequest};
use vmux_app::extension::snapshot::{ExtEntry, Index};
use vmux_app::extension::{
    CatalogSnapshot, ExtensionPlugin, PinBundle, Root, Scope, Seed, ToggleBundle, WriteCompleted,
    WriteTaskRequest,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a browser-extension catalog demo powered by ExtensionPlugin.
    let mut config = DesktopConfig {
        title: ("Vmux Extensions").into(),
        width: 720,
        height: 440,
        startup_page: Some(&EXTENSIONS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            ExtensionPlugin::default(),
            ExtensionDemoPlugin,
        ))
        .run();
}

static EXTENSIONS_PAGE: Page = Page {
    url: "app://feature-extension/",
    component: ExtensionsPageView,
    title: "Extensions",
    permissions: &[
        ExtensionsUiState::PERMISSION,
        ToggleExtensionEvent::PERMISSION,
        PinExtensionEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Seeds an in-memory extension index and handles toggle/pin operations from the UI.
struct ExtensionDemoPlugin;

impl Plugin for ExtensionDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            ExtensionsUiState,
            (ToggleExtensionEvent, PinExtensionEvent),
        >::default())
            .add_systems(Startup, seed_catalog)
            .add_observer(handle_toggle)
            .add_observer(handle_pin)
            .add_systems(Update, (commit_writes, publish_catalog).chain());
    }
}

#[component]
fn ExtensionsPageView() -> Element {
    let binding = use_ui_state::<ExtensionsUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Extensions (vmux_extension)" }
            ul { class: "divide-y divide-zinc-800",
                for ext in state.extensions {
                    li { class: "flex items-center justify-between py-3",
                        span { class: "text-sm font-medium", "{ext.name} v{ext.version}" }
                        div { class: "flex gap-2",
                            button {
                                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                                onclick: {
                                    let id = ext.id.clone();
                                    let enabled = !ext.enabled;
                                    move |_| {
                                        let _ = send_ui_event(&ToggleExtensionEvent {
                                            id: id.clone(),
                                            enabled,
                                            approve_permissions: true,
                                        });
                                    }
                                },
                                if ext.enabled { "Disable" } else { "Approve & Enable" }
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-100 cursor-pointer",
                                onclick: {
                                    let id = ext.id.clone();
                                    let pinned = !ext.pinned;
                                    move |_| {
                                        let _ = send_ui_event(&PinExtensionEvent {
                                            id: id.clone(),
                                            pinned,
                                        });
                                    }
                                },
                                if ext.pinned { "Unpin" } else { "Pin" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn seed_catalog(mut commands: Commands) {
    let mut index = Index::default();
    let mut first = ExtEntry {
        id: FIRST_ID.into(),
        name: "Clipboard Helper".into(),
        version: "1.0.0".into(),
        permissions: vec!["clipboardWrite".into()],
        ..Default::default()
    };
    first.profile_enabled.insert("personal".into(), false);
    let mut second = ExtEntry {
        id: SECOND_ID.into(),
        name: "Reader Mode".into(),
        version: "2.1.0".into(),
        permissions: vec!["activeTab".into()],
        ..Default::default()
    };
    second.profile_enabled.insert("personal".into(), true);
    index.entries.push(first);
    index.entries.push(second);
    commands.spawn((Root("/extensions".into()), Seed(Ok(index))));
}

fn handle_toggle(
    trigger: On<UiEvent<ToggleExtensionEvent>>,
    roots: Query<&Scope, With<Root>>,
    mut commands: Commands,
) {
    let Some(scope) = roots.iter().next() else {
        return;
    };
    let ticket = scope.0.clone();
    let event = trigger.event();
    commands.spawn(ToggleBundle::from((
        ticket,
        "personal".into(),
        ExtToggleRequest {
            id: event.id.clone(),
            enabled: event.enabled,
            approve_permissions: event.approve_permissions,
        },
    )));
}

fn handle_pin(
    trigger: On<UiEvent<PinExtensionEvent>>,
    roots: Query<&Scope, With<Root>>,
    mut commands: Commands,
) {
    let Some(scope) = roots.iter().next() else {
        return;
    };
    let ticket = scope.0.clone();
    let event = trigger.event();
    commands.spawn(PinBundle::from((
        ticket,
        "personal".into(),
        ExtPinRequest {
            id: event.id.clone(),
            pinned: event.pinned,
        },
    )));
}

// Immediately acknowledges catalog write requests in this in-memory demo.
fn commit_writes(
    mut requests: MessageReader<WriteTaskRequest>,
    mut completed: MessageWriter<WriteCompleted>,
) {
    for request in requests.read() {
        completed.write(WriteCompleted {
            ticket: request.ticket.clone(),
            operation: request.operation,
            revision: request.revision,
            result: Ok(()),
        });
    }
}

fn publish_catalog(
    roots: Query<&CatalogSnapshot, With<Root>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ExtensionsUiState>,
) {
    let Some(snapshot) = roots.iter().next() else {
        return;
    };
    let Ok(snapshot) = snapshot.index.as_ref() else {
        return;
    };
    let rows: Vec<ExtensionRow> = snapshot
        .entries
        .iter()
        .map(|entry| ExtensionRow {
            id: entry.id.clone(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            enabled: entry
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false),
            pinned: entry
                .profile_pinned
                .get("personal")
                .copied()
                .unwrap_or(false),
        })
        .collect();
    writer.sync_all(pages, &ExtensionsUiState { extensions: rows });
}

const FIRST_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECOND_ID: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[contract(Default, Eq)]
struct ExtensionRow {
    id: String,
    name: String,
    version: String,
    enabled: bool,
    pinned: bool,
}

#[ui_state(Default, Eq)]
struct ExtensionsUiState {
    extensions: Vec<ExtensionRow>,
}

#[ui_event(Eq)]
struct ToggleExtensionEvent {
    id: String,
    enabled: bool,
    approve_permissions: bool,
}

#[ui_event(Eq)]
struct PinExtensionEvent {
    id: String,
    pinned: bool,
}
