#[cfg(not(feature = "window"))]
use bevy_app::App;
#[cfg(not(feature = "window"))]
use bevy_ecs::prelude::*;
#[cfg(not(feature = "window"))]
use vmux_app::ecs::{
    Icon, Loading, OperationPlugin, Order, OrderPlugin, Pin, PrimitivesPlugin, Ready, RenamePlugin,
    RenameRequest, ReorderRequest, StatusPlugin, Toggle, TogglesPlugin,
};

// Solves feature boilerplate by reusing shared rename, ordering, pin toggle, and mutually
// exclusive status markers across every domain entity.
#[cfg(feature = "window")]
fn main() {
    visual::run();
}

#[cfg(not(feature = "window"))]
fn main() {
    let mut app = App::new();
    app.add_plugins((
        PrimitivesPlugin,
        OperationPlugin,
        RenamePlugin,
        OrderPlugin,
        TogglesPlugin,
        StatusPlugin,
    ));

    let root = app
        .world_mut()
        .spawn((Name::new("Workspace"), Icon::new("folder"), Loading))
        .id();
    let a = app
        .world_mut()
        .spawn((Name::new("Alpha"), Order(10), ChildOf(root)))
        .id();
    let b = app
        .world_mut()
        .spawn((Name::new("Beta"), Order(2), ChildOf(root)))
        .id();

    // Trigger shared vocabulary operations; inserting Ready clears Loading via StatusPlugin.
    app.world_mut()
        .trigger(RenameRequest::new(root, "  Notes  "));
    app.world_mut().trigger(ReorderRequest::before(a, b));
    app.world_mut().trigger(Toggle::<Pin>::new(a));
    app.world_mut().entity_mut(root).insert(Ready);
    app.update();

    println!(
        "root={} ready={} loading={}",
        app.world().get::<Name>(root).unwrap().as_str(),
        app.world().get::<Ready>(root).is_some(),
        app.world().get::<Loading>(root).is_some(),
    );
    println!(
        "orders: alpha={:?} (pinned={}) beta={:?}",
        app.world().get::<Order>(a).unwrap().0,
        app.world().get::<Pin>(a).is_some(),
        app.world().get::<Order>(b).unwrap().0,
    );
}

#[cfg(feature = "window")]
mod visual {
    use bevy_ecs::prelude::*;
    use dioxus::prelude::*;
    use vmux_app::ecs::{
        Icon, Loading, Order, OrderPlugin, Pin, Ready, RenamePlugin, RenameRequest, ReorderRequest,
        StatusPlugin, Toggle, TogglesPlugin,
    };
    use vmux_app::prelude::*;

    pub fn run() {
        let mut config = WindowHostConfig::new("ECS Primitive: Shared Vocabulary")
            .size(720, 520)
            .page(&VOCAB_PAGE)
            .stylesheet(vmux_examples::STYLESHEET);
        if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
            config = config.headless();
        }
        App::new()
            .add_plugins((
                DefaultPlugins.set(WindowHostPlugin::new(config)),
                RenamePlugin,
                OrderPlugin,
                TogglesPlugin,
                StatusPlugin,
                VocabVisualPlugin,
            ))
            .run();
    }

    static VOCAB_PAGE: Page = Page::pane("app://primitive-vocabulary/", VocabView)
        .titled("Vocabulary")
        .with_permissions(&[
            VocabUiState::PERMISSION,
            RenameRootEvent::PERMISSION,
            SetStatusEvent::PERMISSION,
            TogglePinEvent::PERMISSION,
            MoveFirstEvent::PERMISSION,
        ]);

    struct VocabVisualPlugin;

    impl Plugin for VocabVisualPlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(UiPlugin::<
                VocabUiState,
                (
                    RenameRootEvent,
                    SetStatusEvent,
                    TogglePinEvent,
                    MoveFirstEvent,
                ),
            >::default())
                .add_systems(Startup, seed_workspace)
                .add_observer(on_rename)
                .add_observer(on_set_status)
                .add_observer(on_toggle_pin)
                .add_observer(on_move_first)
                .add_systems(Update, publish_state);
        }
    }

    #[component]
    fn VocabView() -> Element {
        let binding = use_ui_state::<VocabUiState>();
        let state = binding.state.read().clone();
        let mut rename_draft = use_signal(String::new);
        rsx! {
            div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
                div { class: "space-y-1",
                    h1 { class: "text-xl font-semibold tracking-tight", "Shared ECS Vocabulary" }
                    p { class: "text-xs text-zinc-400",
                        "RenamePlugin trims names, StatusPlugin keeps Loading/Ready mutually exclusive, TogglesPlugin flips Pin markers, and OrderPlugin reorders siblings."
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                    div { class: "flex items-center justify-between",
                        span { class: "text-base font-semibold text-zinc-100", "{state.root_name}" }
                        div { class: "flex items-center gap-2",
                            span {
                                class: if state.ready {
                                    "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300"
                                } else {
                                    "rounded-full bg-amber-600/25 border border-amber-500/40 px-2.5 py-0.5 text-xs font-medium text-amber-300"
                                },
                                if state.ready { "Ready" } else { "Loading" }
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1 text-xs font-medium text-zinc-200 cursor-pointer",
                                onclick: {
                                    let next_ready = !state.ready;
                                    move |_| {
                                        let _ = send_ui_event(&SetStatusEvent { ready: next_ready });
                                    }
                                },
                                if state.ready { "Set Loading" } else { "Set Ready" }
                            }
                        }
                    }
                    div { class: "flex gap-2",
                        input {
                            class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                            value: "{rename_draft}",
                            placeholder: "Rename workspace (whitespace is trimmed automatically)",
                            oninput: move |event| rename_draft.set(event.value()),
                        }
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                            onclick: move |_| {
                                let name = rename_draft();
                                if !name.trim().is_empty() {
                                    let _ = send_ui_event(&RenameRootEvent { name });
                                    rename_draft.set(String::new());
                                }
                            },
                            "Rename"
                        }
                    }
                }
                div { class: "space-y-2",
                    for item in state.items {
                        div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                            div { class: "flex items-center gap-3",
                                span { class: "text-xs font-mono text-zinc-500 w-10", "#{item.order}" }
                                span { class: "text-sm font-medium text-zinc-100", "{item.name}" }
                                if item.pinned {
                                    span { class: "rounded-full bg-blue-600/25 border border-blue-500/40 px-2 py-0.5 text-xs text-blue-300", "Pinned" }
                                }
                            }
                            div { class: "flex gap-2",
                                button {
                                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1 text-xs font-medium text-zinc-200 cursor-pointer",
                                    onclick: {
                                        let id = item.id;
                                        move |_| {
                                            let _ = send_ui_event(&MoveFirstEvent { id });
                                        }
                                    },
                                    "Move First"
                                }
                                button {
                                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1 text-xs font-medium text-zinc-200 cursor-pointer",
                                    onclick: {
                                        let id = item.id;
                                        move |_| {
                                            let _ = send_ui_event(&TogglePinEvent { id });
                                        }
                                    },
                                    if item.pinned { "Unpin" } else { "Pin" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn seed_workspace(mut commands: Commands) {
        let root = commands
            .spawn((
                VocabRoot,
                Name::new("Workspace"),
                Icon::new("folder"),
                Ready,
            ))
            .id();
        commands.spawn((VocabItem(1), Name::new("Alpha"), Order(10), ChildOf(root)));
        commands.spawn((VocabItem(2), Name::new("Beta"), Order(20), ChildOf(root)));
        commands.spawn((VocabItem(3), Name::new("Gamma"), Order(30), ChildOf(root)));
    }

    fn on_rename(
        trigger: On<UiEvent<RenameRootEvent>>,
        roots: Query<Entity, With<VocabRoot>>,
        mut commands: Commands,
    ) {
        if let Ok(root) = roots.single() {
            commands.trigger(RenameRequest::new(root, trigger.event().name.clone()));
        }
    }

    fn on_set_status(
        trigger: On<UiEvent<SetStatusEvent>>,
        roots: Query<Entity, With<VocabRoot>>,
        mut commands: Commands,
    ) {
        if let Ok(root) = roots.single() {
            if trigger.event().ready {
                commands.entity(root).insert(Ready);
            } else {
                commands.entity(root).insert(Loading);
            }
        }
    }

    fn on_toggle_pin(
        trigger: On<UiEvent<TogglePinEvent>>,
        items: Query<(Entity, &VocabItem)>,
        mut commands: Commands,
    ) {
        let wanted = trigger.event().id;
        if let Some((entity, _)) = items.iter().find(|(_, item)| item.0 == wanted) {
            commands.trigger(Toggle::<Pin>::new(entity));
        }
    }

    fn on_move_first(
        trigger: On<UiEvent<MoveFirstEvent>>,
        items: Query<(Entity, &VocabItem, &Order)>,
        mut commands: Commands,
    ) {
        let wanted = trigger.event().id;
        let Some((target, _, _)) = items.iter().find(|(_, item, _)| item.0 == wanted) else {
            return;
        };
        let Some((first, _, _)) = items.iter().min_by_key(|(_, _, order)| order.0) else {
            return;
        };
        if target != first {
            commands.trigger(ReorderRequest::before(target, first));
        }
    }

    fn publish_state(
        roots: Query<(&Name, Option<&Ready>), With<VocabRoot>>,
        items: Query<(&VocabItem, &Name, &Order, Option<&Pin>)>,
        pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
        mut writer: UiStateWriter<VocabUiState>,
    ) {
        let Ok((root_name, ready)) = roots.single() else {
            return;
        };
        let mut rows: Vec<VocabRow> = items
            .iter()
            .map(|(item, name, order, pin)| VocabRow {
                id: item.0,
                name: name.as_str().to_string(),
                order: order.0,
                pinned: pin.is_some(),
            })
            .collect();
        rows.sort_by_key(|row| (row.order, row.id));
        writer.sync_all(
            pages,
            &VocabUiState {
                root_name: root_name.as_str().to_string(),
                ready: ready.is_some(),
                items: rows,
            },
        );
    }

    #[derive(Component)]
    struct VocabRoot;

    #[derive(Component)]
    struct VocabItem(u32);

    #[contract(Default, Eq)]
    struct VocabRow {
        id: u32,
        name: String,
        order: u32,
        pinned: bool,
    }

    #[ui_state(Default, Eq)]
    struct VocabUiState {
        root_name: String,
        ready: bool,
        items: Vec<VocabRow>,
    }

    #[ui_event(Eq)]
    struct RenameRootEvent {
        name: String,
    }

    #[ui_event(Eq)]
    struct SetStatusEvent {
        ready: bool,
    }

    #[ui_event(Eq)]
    struct TogglePinEvent {
        id: u32,
    }

    #[ui_event(Eq)]
    struct MoveFirstEvent {
        id: u32,
    }
}
