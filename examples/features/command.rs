use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::command::{
    Binding, CommandDefinition, CommandDispatch, CommandInvocation, CommandRuntimePlugin, KeyCombo,
    KeyContext, Keymap, Shortcut, WriteCommandRequests,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch an interactive command registry and context-aware shortcut resolver.
    let mut config = DesktopConfig {
        title: ("Vmux Command Registry").into(),
        width: 820,
        height: 620,
        startup_page: Some(&COMMAND_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            CommandDemoPlugin,
        ))
        .run();
}

static COMMAND_PAGE: Page = Page {
    url: "app://feature-command/",
    component: CommandPageView,
    title: "Commands",
    permissions: &[
        CommandDemoUiState::PERMISSION,
        InvokeCommandEvent::PERMISSION,
        ResolveShortcutEvent::PERMISSION,
        ToggleEditorContextEvent::PERMISSION,
        FilterCommandsEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Composes CommandRuntimePlugin with UI filters, shortcut lookup, and dispatch logging.
struct CommandDemoPlugin;

impl Plugin for CommandDemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CommandDemoState>()
            .init_resource::<PendingInvocations>()
            .add_plugins((
                CommandRuntimePlugin,
                UiPlugin::<
                    CommandDemoUiState,
                    (
                        InvokeCommandEvent,
                        ResolveShortcutEvent,
                        ToggleEditorContextEvent,
                        FilterCommandsEvent,
                    ),
                >::default(),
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

#[component]
fn CommandPageView() -> Element {
    let binding = use_ui_state::<CommandDemoUiState>();
    let state = binding.state.read().clone();
    let mut shortcut_draft = use_signal(|| String::from("Super+Shift+f"));
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Command Registry (vmux_command)" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{state.filter}",
                    placeholder: "Filter commands by id, label, or group...",
                    oninput: move |event| {
                        let _ = send_ui_event(&FilterCommandsEvent { query: event.value() });
                    },
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ToggleEditorContextEvent);
                    },
                    if state.editor_context { "Context: editor (ON)" } else { "Context: editor (OFF)" }
                }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{shortcut_draft}",
                    placeholder: "Key combo (e.g. Super+k or Super+Shift+f)",
                    oninput: move |event| shortcut_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ResolveShortcutEvent { combo: shortcut_draft() });
                    },
                    "Resolve & Dispatch"
                }
            }
            if !state.last_resolution.is_empty() {
                p { class: "text-sm text-zinc-400", "{state.last_resolution}" }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Registered Commands ({state.commands.len()})" }
            ul { class: "space-y-2",
                for command in state.commands.iter() {
                    li {
                        key: "{command.id}",
                        class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2.5",
                        div { class: "text-sm",
                            strong { class: "font-medium text-zinc-100", "{command.label}" }
                            span { class: "text-zinc-400", " [{command.group}] {command.id} {command.shortcut}" }
                        }
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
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
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Dispatch Log" }
            ul { class: "space-y-2",
                for entry in state.dispatch_log.iter() {
                    li { class: "rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-sm font-mono text-zinc-300", "{entry}" }
                }
            }
        }
    }
}

fn seed_commands(mut commands: Commands) {
    let direct =
        |id: &str, label: &str, group: &str, key: &str, when: Option<&str>| CommandDefinition {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            shortcuts: vec![vmux_manifest::command::CommandShortcut {
                chord: false,
                key: key.into(),
                when: when.map(str::to_string),
                repeatable: false,
            }],
            ..Default::default()
        };
    let entries = [
        direct("demo.new_file", "New File", "File", "Super+n", None),
        direct(
            "demo.toggle_sidebar",
            "Toggle Sidebar",
            "View",
            "Super+b",
            None,
        ),
        direct(
            "demo.focus_search",
            "Focus Search",
            "Navigate",
            "Super+k",
            None,
        ),
        direct("demo.reload", "Reload Workspace", "System", "Super+r", None),
        direct(
            "demo.format_document",
            "Format Document",
            "Editor",
            "Super+Shift+f",
            Some("editor"),
        ),
    ];
    for definition in entries {
        commands.spawn(definition);
    }
}

// Rebuilds the active Keymap whenever new CommandDefinition entities are spawned.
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
    *keymap = Keymap::from(&all);
}

fn on_invoke_event(
    trigger: On<UiEvent<InvokeCommandEvent>>,
    mut pending: ResMut<PendingInvocations>,
) {
    let id = trigger.event().id.trim();
    if !id.is_empty() {
        pending.0.push(id.to_string());
    }
}

// Resolves a typed shortcut string in the current KeyContext and queues its command.
fn on_resolve_shortcut(
    trigger: On<UiEvent<ResolveShortcutEvent>>,
    keymaps: Query<&Keymap>,
    mut state: ResMut<CommandDemoState>,
    mut pending: ResMut<PendingInvocations>,
) {
    let raw = trigger.event().combo.trim();
    if raw.is_empty() {
        return;
    }
    let Some(combo) = (raw).parse::<KeyCombo>().ok() else {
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
    let view = vmux_manifest::command::KeymapView::from((keymap, &context));
    let matched = (&view)
        .into_iter()
        .find_map(|binding| match &binding.shortcut {
            Shortcut::Direct(bound)
                if *bound == combo && keymap.registered.contains(&binding.command) =>
            {
                Some(binding.command.clone())
            }
            _ => None,
        });
    if let Some(command) = matched {
        state.last_resolution = format!("{raw} -> {command}");
        pending.0.push(command.to_string());
    } else {
        state.last_resolution = format!("{raw} -> (unbound in current context)");
    }
}

fn on_toggle_context(
    _trigger: On<UiEvent<ToggleEditorContextEvent>>,
    mut state: ResMut<CommandDemoState>,
) {
    state.editor_context = !state.editor_context;
}

fn on_filter_commands(
    trigger: On<UiEvent<FilterCommandsEvent>>,
    mut state: ResMut<CommandDemoState>,
) {
    state.filter = trigger.event().query.clone();
}

fn flush_invocations(
    mut pending: ResMut<PendingInvocations>,
    mut writer: MessageWriter<CommandInvocation>,
) {
    for id in pending.0.drain(..) {
        writer.write(CommandInvocation::from((Entity::PLACEHOLDER, id)));
    }
}

fn on_command_dispatch(
    trigger: On<CommandDispatch>,
    definitions: Query<&CommandDefinition>,
    mut state: ResMut<CommandDemoState>,
) {
    state.sequence += 1;
    let id = trigger.event().invocation.id.clone();
    let label = definitions
        .get(trigger.event().command)
        .map(|definition| definition.label.as_str())
        .unwrap_or(id.as_str());
    let entry = format!("#{} {} ({id})", state.sequence, label);
    state.dispatch_log.insert(0, entry);
    state.dispatch_log.truncate(12);
}

fn publish_commands(
    state: Res<CommandDemoState>,
    definitions: Query<&CommandDefinition>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<CommandDemoUiState>,
) {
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
            shortcut: definition.shortcut_label.clone().unwrap_or_else(|| {
                Vec::<Binding>::from(definition)
                    .into_iter()
                    .next()
                    .map(|binding| binding.shortcut.to_string())
                    .unwrap_or_default()
            }),
        })
        .collect();
    commands.sort_by(|a, b| a.id.cmp(&b.id));

    writer.sync_all(
        pages,
        &CommandDemoUiState {
            editor_context: state.editor_context,
            filter: state.filter.clone(),
            commands,
            last_resolution: state.last_resolution.clone(),
            dispatch_log: state.dispatch_log.clone(),
        },
    );
}

#[contract(Default, Eq)]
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
