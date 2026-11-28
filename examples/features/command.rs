use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use vmux_app::command::{
    CommandDefinition, CommandDispatch, CommandInvocation, CommandRuntimePlugin, KeyCombo,
    KeyContext, Keymap, WriteCommandRequests,
};
use vmux_app::prelude::*;

#[derive(
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
    Serialize,
    Deserialize,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
)]
struct CommandItemView {
    id: String,
    label: String,
    group: String,
    shortcut: String,
}

#[ui_state(Default, Eq)]
struct CommandDemoUiState {
    editor_context: bool,
    filter: String,
    commands: Vec<CommandItemView>,
    last_resolution: String,
    dispatch_log: Vec<String>,
}

#[ui_event(Eq)]
struct InvokeCommandEvent {
    id: String,
}

#[ui_event(Eq)]
struct ResolveShortcutEvent {
    combo: String,
}

#[ui_event(Eq)]
struct ToggleEditorContextEvent;

#[ui_event(Eq)]
struct FilterCommandsEvent {
    query: String,
}

#[derive(Resource, Default)]
struct CommandDemoState {
    editor_context: bool,
    filter: String,
    last_resolution: String,
    dispatch_log: Vec<String>,
    sequence: u64,
}

#[derive(Resource, Default)]
struct PendingInvocations(Vec<String>);

struct CommandDemoPlugin;

impl Plugin for CommandDemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CommandDemoState>()
            .init_resource::<PendingInvocations>()
            .add_plugins((
                CommandRuntimePlugin,
                UiStatePlugin::<CommandDemoUiState>::default(),
                UiIpcEventPlugin::<InvokeCommandEvent>::default(),
                UiIpcEventPlugin::<ResolveShortcutEvent>::default(),
                UiIpcEventPlugin::<ToggleEditorContextEvent>::default(),
                UiIpcEventPlugin::<FilterCommandsEvent>::default(),
            ))
            .add_systems(Startup, seed_commands)
            .add_systems(
                Update,
                (
                    sync_keymap,
                    flush_invocations.in_set(WriteCommandRequests),
                    publish_commands,
                ),
            )
            .add_observer(on_invoke_event)
            .add_observer(on_resolve_shortcut)
            .add_observer(on_toggle_context)
            .add_observer(on_filter_commands)
            .add_observer(on_command_dispatch);
    }
}

fn seed_commands(mut commands: Commands) {
    let entries = [
        CommandDefinition::new("demo.new_file", "New File", "File").direct("Super+n"),
        CommandDefinition::new("demo.toggle_sidebar", "Toggle Sidebar", "View").direct("Super+b"),
        CommandDefinition::new("demo.focus_search", "Focus Search", "Navigate").direct("Super+k"),
        CommandDefinition::new("demo.reload", "Reload Workspace", "System").direct("Super+r"),
        CommandDefinition::new("demo.format_document", "Format Document", "Editor")
            .direct_when("Super+Shift+f", Some("editor")),
    ];
    for definition in entries {
        commands.spawn(definition);
    }
}

fn sync_keymap(
    added: Query<(), Added<CommandDefinition>>,
    definitions: Query<&CommandDefinition>,
    mut keymaps: Query<&mut Keymap>,
) {
    if added.is_empty() {
        return;
    }
    let Ok(mut keymap) = keymaps.single_mut() else {
        return;
    };
    let all: Vec<CommandDefinition> = definitions.iter().cloned().collect();
    *keymap = Keymap::defaults_with(&all);
}

fn on_invoke_event(
    trigger: On<UiIpcInput<InvokeCommandEvent>>,
    mut pending: ResMut<PendingInvocations>,
) {
    let id = trigger.event().id.trim();
    if !id.is_empty() {
        pending.0.push(id.to_string());
    }
}

fn on_resolve_shortcut(
    trigger: On<UiIpcInput<ResolveShortcutEvent>>,
    keymaps: Query<&Keymap>,
    mut state: ResMut<CommandDemoState>,
    mut pending: ResMut<PendingInvocations>,
) {
    let raw = trigger.event().combo.trim();
    if raw.is_empty() {
        return;
    }
    let Some(combo) = KeyCombo::parse(raw) else {
        state.last_resolution = format!("Unrecognized shortcut: {raw}");
        return;
    };
    let Ok(keymap) = keymaps.single() else {
        state.last_resolution = String::from("Keymap not initialized");
        return;
    };
    let context: KeyContext = if state.editor_context {
        std::iter::once(String::from("editor")).collect()
    } else {
        KeyContext::default()
    };
    if let Some(command) = keymap.in_context(&context).direct(&combo) {
        state.last_resolution = format!("{raw} -> {command}");
        pending.0.push(command.to_string());
    } else {
        state.last_resolution = format!("{raw} -> (unbound in current context)");
    }
}

fn on_toggle_context(
    _trigger: On<UiIpcInput<ToggleEditorContextEvent>>,
    mut state: ResMut<CommandDemoState>,
) {
    state.editor_context = !state.editor_context;
}

fn on_filter_commands(
    trigger: On<UiIpcInput<FilterCommandsEvent>>,
    mut state: ResMut<CommandDemoState>,
) {
    state.filter = trigger.event().query.clone();
}

fn flush_invocations(
    mut pending: ResMut<PendingInvocations>,
    mut writer: MessageWriter<CommandInvocation>,
) {
    for id in pending.0.drain(..) {
        writer.write(CommandInvocation::new(Entity::PLACEHOLDER, id));
    }
}

fn on_command_dispatch(
    trigger: On<CommandDispatch>,
    definitions: Query<&CommandDefinition>,
    mut state: ResMut<CommandDemoState>,
) {
    state.sequence += 1;
    let id = trigger.event().invocation().id.clone();
    let label = definitions
        .get(trigger.event().command())
        .map(|definition| definition.label.as_str())
        .unwrap_or(id.as_str());
    let entry = format!("#{} {} ({id})", state.sequence, label);
    state.dispatch_log.insert(0, entry);
    state.dispatch_log.truncate(12);
}

type ReadyOrUpdatedPages<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<HostedPage>,
        With<UiIpcReady>,
        Or<(
            Added<UiIpcReady>,
            Changed<UiIpcGeneration>,
            Changed<UiIpcNavigationRevision>,
            Changed<UiIpcEpoch>,
        )>,
    ),
>;

fn publish_commands(
    state: Res<CommandDemoState>,
    definitions: Query<&CommandDefinition>,
    changed_definitions: Query<(), Changed<CommandDefinition>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<CommandDemoUiState>,
) {
    if !state.is_changed() && changed_definitions.is_empty() && updated_pages.is_empty() {
        return;
    }
    let needle = state.filter.trim().to_lowercase();
    let mut commands: Vec<CommandItemView> = definitions
        .iter()
        .filter(|definition| {
            needle.is_empty()
                || definition.id.to_lowercase().contains(&needle)
                || definition.label.to_lowercase().contains(&needle)
                || definition.group.to_lowercase().contains(&needle)
        })
        .map(|definition| CommandItemView {
            id: definition.id.clone(),
            label: definition.label.clone(),
            group: definition.group.clone(),
            shortcut: definition.shortcut_label(),
        })
        .collect();
    commands.sort_by(|a, b| a.id.cmp(&b.id));

    for page in &pages {
        writer.push(
            page,
            CommandDemoUiState {
                editor_context: state.editor_context,
                filter: state.filter.clone(),
                commands: commands.clone(),
                last_resolution: state.last_resolution.clone(),
                dispatch_log: state.dispatch_log.clone(),
            },
        );
    }
}

#[component]
fn CommandPageView() -> Element {
    let binding = use_ui_state::<CommandDemoUiState>();
    let state = binding.state.read().clone();
    let mut shortcut_draft = use_signal(|| String::from("Super+Shift+f"));
    rsx! {
        div { class: "root",
            h1 { "Vmux Command Registry (vmux_command)" }
            div { class: "row",
                input {
                    value: "{state.filter}",
                    placeholder: "Filter commands by id, label, or group...",
                    oninput: move |event| {
                        let _ = send_ui_event(&FilterCommandsEvent { query: event.value() });
                    },
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&ToggleEditorContextEvent);
                    },
                    if state.editor_context { "Context: editor (ON)" } else { "Context: editor (OFF)" }
                }
            }
            div { class: "row",
                input {
                    value: "{shortcut_draft}",
                    placeholder: "Key combo (e.g. Super+k or Super+Shift+f)",
                    oninput: move |event| shortcut_draft.set(event.value()),
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&ResolveShortcutEvent { combo: shortcut_draft() });
                    },
                    "Resolve & Dispatch"
                }
            }
            if !state.last_resolution.is_empty() {
                p { class: "meta", "{state.last_resolution}" }
            }
            h2 { "Registered Commands ({state.commands.len()})" }
            ul {
                for command in state.commands.iter() {
                    li { key: "{command.id}",
                        div {
                            strong { "{command.label}" }
                            span { class: "meta", " [{command.group}] {command.id} {command.shortcut}" }
                        }
                        button {
                            onclick: {
                                let id = command.id.clone();
                                move |_| {
                                    let _ = send_ui_event(&InvokeCommandEvent { id: id.clone() });
                                }
                            },
                            "Run"
                        }
                    }
                }
            }
            h2 { "Dispatch Log" }
            ul {
                for entry in state.dispatch_log.iter() {
                    li { "{entry}" }
                }
            }
        }
    }
}

static COMMAND_PAGE: Page = Page {
    permissions: &[
        CommandDemoUiState::PERMISSION,
        InvokeCommandEvent::PERMISSION,
        ResolveShortcutEvent::PERMISSION,
        ToggleEditorContextEvent::PERMISSION,
        FilterCommandsEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-command/", CommandPageView).titled("Commands")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:10px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}ul{list-style:none;padding:0;display:flex;flex-direction:column;gap:8px}li{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:10px 12px;display:flex;justify-content:space-between;align-items:center}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux Command Registry")
        .size(820, 620)
        .page(&COMMAND_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            CommandDemoPlugin,
        ))
        .run();
}
