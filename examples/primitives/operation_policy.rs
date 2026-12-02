#[cfg(not(feature = "window"))]
use bevy_app::App;
#[cfg(not(feature = "window"))]
use bevy_ecs::prelude::*;
#[cfg(not(feature = "window"))]
use vmux_app::VmuxPlugin;
#[cfg(not(feature = "window"))]
use vmux_app::ecs::{
    Operation, OperationCompleted, OperationPolicy, OperationState, OperationTarget,
};

// Solves overlapping async mutations on the same target: FIFO queuing for writes
// (SerializePerTarget) and automatic cancellation of superseded fetches (SupersedePrevious).
#[cfg(feature = "window")]
fn main() {
    visual::run();
}

#[cfg(not(feature = "window"))]
fn main() {
    let mut app = App::new();
    app.add_plugins(VmuxPlugin::builder().jobs(true).build());

    let target = app.world_mut().spawn(Name::new("Document")).id();

    // SerializePerTarget runs only one `doc.save` at a time for the same target.
    let first = app
        .world_mut()
        .spawn((
            Operation::bundle("doc.save").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            Operation::bundle("doc.save").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
        ))
        .id();

    app.update();
    println!(
        "queued: first={:?} second={:?}",
        app.world().get::<OperationState>(first).unwrap(),
        app.world().get::<OperationState>(second).unwrap(),
    );

    app.world_mut().trigger(OperationCompleted {
        entity: first,
        result: Ok(()),
    });
    app.update();
    println!(
        "after first completed: first={:?} second={:?}",
        app.world().get::<OperationState>(first).unwrap(),
        app.world().get::<OperationState>(second).unwrap(),
    );

    // SupersedePrevious cancels an in-flight `doc.sync` when a newer one arrives.
    let older = app
        .world_mut()
        .spawn((
            Operation::bundle("doc.sync").unwrap().running(),
            OperationTarget::new(target),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    let newer = app
        .world_mut()
        .spawn((
            Operation::bundle("doc.sync").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    app.update();
    println!(
        "superseded: older={:?} newer={:?}",
        app.world().get::<OperationState>(older).unwrap(),
        app.world().get::<OperationState>(newer).unwrap(),
    );
}

#[cfg(feature = "window")]
mod visual {
    use bevy_ecs::prelude::*;
    use dioxus::prelude::*;
    use vmux_app::ecs::{
        Operation, OperationCompleted, OperationPolicy, OperationState, OperationTarget,
    };
    use vmux_app::prelude::*;

    pub fn run() {
        let mut config = WindowHostConfig::new("ECS Primitive: OperationPolicy")
            .size(760, 520)
            .page(&POLICY_PAGE)
            .stylesheet(vmux_examples::STYLESHEET);
        if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
            config = config.headless();
        }
        App::new()
            .add_plugins((
                DefaultPlugins.set(WindowHostPlugin::new(config)),
                PolicyVisualPlugin,
            ))
            .run();
    }

    static POLICY_PAGE: Page = Page::pane("app://primitive-operation-policy/", PolicyView)
        .titled("Operation Policies")
        .with_permissions(&[
            PolicyUiState::PERMISSION,
            SpawnOpEvent::PERMISSION,
            CompleteOpEvent::PERMISSION,
        ]);

    struct PolicyVisualPlugin;

    impl Plugin for PolicyVisualPlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(UiPlugin::<PolicyUiState, (SpawnOpEvent, CompleteOpEvent)>::default())
                .add_systems(Startup, seed_operations)
                .add_observer(on_spawn)
                .add_observer(on_complete)
                .add_systems(Update, publish_state);
        }
    }

    #[component]
    fn PolicyView() -> Element {
        let binding = use_ui_state::<PolicyUiState>();
        let state = binding.state.read().clone();
        rsx! {
            div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
                div { class: "space-y-1",
                    h1 { class: "text-xl font-semibold tracking-tight", "OperationPlugin Policies" }
                    p { class: "text-xs text-zinc-400",
                        "Compare SerializePerTarget (queues doc.save one at a time) against SupersedePrevious (cancels in-flight doc.sync when a newer request arrives)."
                    }
                }
                div { class: "grid grid-cols-2 gap-4",
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                        div { class: "flex items-center justify-between",
                            div {
                                h2 { class: "text-sm font-semibold text-zinc-100", "SerializePerTarget" }
                                p { class: "text-xs text-zinc-400", "doc.save FIFO queue" }
                            }
                            button {
                                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                                onclick: move |_| {
                                    let _ = send_ui_event(&SpawnOpEvent { kind: "doc.save".into() });
                                },
                                "+ Spawn Save"
                            }
                        }
                        div { class: "space-y-2",
                            for op in state.saves {
                                OpCard { op }
                            }
                        }
                    }
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                        div { class: "flex items-center justify-between",
                            div {
                                h2 { class: "text-sm font-semibold text-zinc-100", "SupersedePrevious" }
                                p { class: "text-xs text-zinc-400", "doc.sync latest-wins" }
                            }
                            button {
                                class: "rounded-lg bg-amber-600 hover:bg-amber-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                                onclick: move |_| {
                                    let _ = send_ui_event(&SpawnOpEvent { kind: "doc.sync".into() });
                                },
                                "+ Spawn Sync"
                            }
                        }
                        div { class: "space-y-2",
                            for op in state.syncs {
                                OpCard { op }
                            }
                        }
                    }
                }
            }
        }
    }

    #[component]
    fn OpCard(op: OpRow) -> Element {
        let badge_class = match op.state.as_str() {
            "Running" => {
                "rounded-full bg-blue-600/25 border border-blue-500/40 px-2 py-0.5 text-xs text-blue-300"
            }
            "Succeeded" => {
                "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2 py-0.5 text-xs text-emerald-300"
            }
            "Canceled" => {
                "rounded-full bg-red-600/25 border border-red-500/40 px-2 py-0.5 text-xs text-red-300"
            }
            _ => {
                "rounded-full bg-zinc-800 border border-zinc-700 px-2 py-0.5 text-xs text-zinc-300"
            }
        };
        let can_complete = op.state == "Running";
        let id = op.id;
        rsx! {
            div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2",
                div { class: "flex items-center gap-2",
                    span { class: "text-xs font-mono text-zinc-200", "#{op.id}" }
                    span { class: badge_class, "{op.state}" }
                }
                if can_complete {
                    button {
                        class: "rounded border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-2 py-1 text-xs text-zinc-100 cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&CompleteOpEvent { id });
                        },
                        "Complete"
                    }
                }
            }
        }
    }

    fn seed_operations(mut commands: Commands) {
        let target = commands.spawn((PolicyTarget, Name::new("Document"))).id();
        commands.spawn((
            TrackedOp {
                id: 1,
                kind: "doc.save",
            },
            Operation::bundle("doc.save").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
        ));
        commands.spawn((
            TrackedOp {
                id: 2,
                kind: "doc.save",
            },
            Operation::bundle("doc.save").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
        ));
        commands.spawn((
            TrackedOp {
                id: 3,
                kind: "doc.sync",
            },
            Operation::bundle("doc.sync").unwrap().running(),
            OperationTarget::new(target),
            OperationPolicy::SupersedePrevious,
        ));
        commands.insert_resource(NextOpId(4));
    }

    fn on_spawn(
        trigger: On<UiEvent<SpawnOpEvent>>,
        targets: Query<Entity, With<PolicyTarget>>,
        mut next_id: ResMut<NextOpId>,
        mut commands: Commands,
    ) {
        let Ok(target) = targets.single() else {
            return;
        };
        let id = next_id.0;
        next_id.0 += 1;
        if trigger.event().kind == "doc.save" {
            commands.spawn((
                TrackedOp {
                    id,
                    kind: "doc.save",
                },
                Operation::bundle("doc.save").unwrap(),
                OperationTarget::new(target),
                OperationPolicy::SerializePerTarget,
            ));
        } else {
            commands.spawn((
                TrackedOp {
                    id,
                    kind: "doc.sync",
                },
                Operation::bundle("doc.sync").unwrap().running(),
                OperationTarget::new(target),
                OperationPolicy::SupersedePrevious,
            ));
        }
    }

    fn on_complete(
        trigger: On<UiEvent<CompleteOpEvent>>,
        ops: Query<(Entity, &TrackedOp)>,
        mut commands: Commands,
    ) {
        let wanted = trigger.event().id;
        if let Some((entity, _)) = ops.iter().find(|(_, op)| op.id == wanted) {
            commands.trigger(OperationCompleted {
                entity,
                result: Ok(()),
            });
        }
    }

    fn publish_state(
        ops: Query<(&TrackedOp, &OperationState)>,
        pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
        mut writer: UiStateWriter<PolicyUiState>,
    ) {
        let mut saves = Vec::new();
        let mut syncs = Vec::new();
        for (op, state) in &ops {
            let row = OpRow {
                id: op.id,
                state: format!("{state:?}"),
            };
            if op.kind == "doc.save" {
                saves.push(row);
            } else {
                syncs.push(row);
            }
        }
        saves.sort_by_key(|row| row.id);
        syncs.sort_by_key(|row| row.id);
        writer.sync_all(pages, &PolicyUiState { saves, syncs });
    }

    #[derive(Component)]
    struct PolicyTarget;

    #[derive(Component)]
    struct TrackedOp {
        id: u32,
        kind: &'static str,
    }

    #[derive(Resource)]
    struct NextOpId(u32);

    #[contract(Default, Eq)]
    struct OpRow {
        id: u32,
        state: String,
    }

    #[ui_state(Default, Eq)]
    struct PolicyUiState {
        saves: Vec<OpRow>,
        syncs: Vec<OpRow>,
    }

    #[ui_event(Eq)]
    struct SpawnOpEvent {
        kind: String,
    }

    #[ui_event(Eq)]
    struct CompleteOpEvent {
        id: u32,
    }
}
