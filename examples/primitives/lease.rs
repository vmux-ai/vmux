#[cfg(not(feature = "window"))]
use bevy_app::App;
#[cfg(not(feature = "window"))]
use vmux_app::ecs::{LeaseGranted, LeasePlugin, LeaseRequest};

// Solves FIFO reader/writer coordination on a shared resource key with automatic release
// when the holder entity is despawned.
#[cfg(feature = "window")]
fn main() {
    visual::run();
}

#[cfg(not(feature = "window"))]
fn main() {
    let mut app = App::new();
    app.add_plugins(LeasePlugin::<FileKey>::default());

    let writer = app
        .world_mut()
        .spawn(LeaseRequest::exclusive(FileKey("notes.md")))
        .id();
    let reader_a = app
        .world_mut()
        .spawn(LeaseRequest::shared(FileKey("notes.md")))
        .id();
    let reader_b = app
        .world_mut()
        .spawn(LeaseRequest::shared(FileKey("notes.md")))
        .id();

    app.update();
    println!(
        "step 1: writer={:?} reader_a={:?} reader_b={:?}",
        app.world()
            .get::<LeaseGranted<FileKey>>(writer)
            .map(LeaseGranted::mode),
        app.world()
            .get::<LeaseGranted<FileKey>>(reader_a)
            .map(LeaseGranted::mode),
        app.world()
            .get::<LeaseGranted<FileKey>>(reader_b)
            .map(LeaseGranted::mode),
    );

    // Despawning the writer immediately grants the queued shared readers.
    app.world_mut().despawn(writer);
    println!(
        "step 2 (after writer despawn): reader_a={:?} reader_b={:?}",
        app.world()
            .get::<LeaseGranted<FileKey>>(reader_a)
            .map(LeaseGranted::mode),
        app.world()
            .get::<LeaseGranted<FileKey>>(reader_b)
            .map(LeaseGranted::mode),
    );
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FileKey(&'static str);

#[cfg(feature = "window")]
mod visual {
    use super::FileKey;
    use bevy_ecs::prelude::*;
    use dioxus::prelude::*;
    use vmux_app::ecs::{LeaseGranted, LeaseMode, LeasePlugin, LeaseRequest};
    use vmux_app::prelude::*;

    pub fn run() {
        let mut config = WindowHostConfig::new("ECS Primitive: LeasePlugin")
            .size(720, 500)
            .page(&LEASE_PAGE)
            .stylesheet(vmux_examples::STYLESHEET);
        if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
            config = config.headless();
        }
        App::new()
            .add_plugins((
                DefaultPlugins.set(WindowHostPlugin::new(config)),
                LeasePlugin::<FileKey>::default(),
                LeaseVisualPlugin,
            ))
            .run();
    }

    static LEASE_PAGE: Page = Page::pane("app://primitive-lease/", LeaseView)
        .titled("Leases")
        .with_permissions(&[
            LeaseUiState::PERMISSION,
            SpawnLeaseEvent::PERMISSION,
            ReleaseLeaseEvent::PERMISSION,
        ]);

    struct LeaseVisualPlugin;

    impl Plugin for LeaseVisualPlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(
                UiPlugin::<LeaseUiState, (SpawnLeaseEvent, ReleaseLeaseEvent)>::default(),
            )
            .add_systems(Startup, seed_leases)
            .add_observer(on_spawn)
            .add_observer(on_release)
            .add_systems(Update, publish_state);
        }
    }

    #[component]
    fn LeaseView() -> Element {
        let binding = use_ui_state::<LeaseUiState>();
        let state = binding.state.read().clone();
        rsx! {
            div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
                div { class: "space-y-1",
                    h1 { class: "text-xl font-semibold tracking-tight", "LeasePlugin<FileKey> — notes.md" }
                    p { class: "text-xs text-zinc-400",
                        "Arbitrates FIFO exclusive-writer and concurrent shared-reader leases. Releasing (despawning) an exclusive holder immediately grants queued readers."
                    }
                }
                div { class: "flex flex-wrap gap-2",
                    button {
                        class: "rounded-lg bg-amber-600 hover:bg-amber-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&SpawnLeaseEvent { exclusive: true });
                        },
                        "+ Exclusive Writer"
                    }
                    button {
                        class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&SpawnLeaseEvent { exclusive: false });
                        },
                        "+ Shared Reader"
                    }
                }
                div { class: "space-y-2",
                    if state.entries.is_empty() {
                        div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 text-sm text-zinc-400",
                            "No active or queued leases on notes.md."
                        }
                    }
                    for entry in state.entries {
                        div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                            div { class: "flex items-center gap-3",
                                span { class: "text-sm font-medium text-zinc-100", "{entry.label}" }
                                span {
                                    class: if entry.granted {
                                        "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300"
                                    } else {
                                        "rounded-full bg-zinc-800 border border-zinc-700 px-2.5 py-0.5 text-xs font-medium text-zinc-400"
                                    },
                                    if entry.granted { "Granted ({entry.mode})" } else { "Queued ({entry.mode})" }
                                }
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-red-900/60 hover:border-red-700 px-3 py-1 text-xs font-medium text-zinc-200 cursor-pointer",
                                onclick: {
                                    let id = entry.id;
                                    move |_| {
                                        let _ = send_ui_event(&ReleaseLeaseEvent { id });
                                    }
                                },
                                "Despawn / Release"
                            }
                        }
                    }
                }
            }
        }
    }

    fn seed_leases(mut commands: Commands) {
        commands.spawn((
            LeaseEntry(1),
            Name::new("Writer #1"),
            LeaseRequest::exclusive(FileKey("notes.md")),
        ));
        commands.spawn((
            LeaseEntry(2),
            Name::new("Reader #2"),
            LeaseRequest::shared(FileKey("notes.md")),
        ));
        commands.spawn((
            LeaseEntry(3),
            Name::new("Reader #3"),
            LeaseRequest::shared(FileKey("notes.md")),
        ));
        commands.insert_resource(NextLeaseId(4));
    }

    fn on_spawn(
        trigger: On<UiEvent<SpawnLeaseEvent>>,
        mut next_id: ResMut<NextLeaseId>,
        mut commands: Commands,
    ) {
        let id = next_id.0;
        next_id.0 += 1;
        if trigger.event().exclusive {
            commands.spawn((
                LeaseEntry(id),
                Name::new(format!("Writer #{id}")),
                LeaseRequest::exclusive(FileKey("notes.md")),
            ));
        } else {
            commands.spawn((
                LeaseEntry(id),
                Name::new(format!("Reader #{id}")),
                LeaseRequest::shared(FileKey("notes.md")),
            ));
        }
    }

    fn on_release(
        trigger: On<UiEvent<ReleaseLeaseEvent>>,
        entries: Query<(Entity, &LeaseEntry)>,
        mut commands: Commands,
    ) {
        let wanted = trigger.event().id;
        if let Some((entity, _)) = entries.iter().find(|(_, entry)| entry.0 == wanted) {
            commands.entity(entity).despawn();
        }
    }

    type LeaseEntryQuery<'a> = (
        &'a LeaseEntry,
        &'a Name,
        Option<&'a LeaseRequest<FileKey>>,
        Option<&'a LeaseGranted<FileKey>>,
    );

    fn publish_state(
        entries: Query<LeaseEntryQuery<'_>>,
        pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
        mut writer: UiStateWriter<LeaseUiState>,
    ) {
        let mut rows: Vec<LeaseRow> = entries
            .iter()
            .map(|(entry, name, request, granted)| {
                let mode = granted
                    .map(LeaseGranted::mode)
                    .or_else(|| request.map(LeaseRequest::mode))
                    .unwrap_or(LeaseMode::Shared);
                LeaseRow {
                    id: entry.0,
                    label: name.as_str().to_string(),
                    mode: match mode {
                        LeaseMode::Exclusive => "Exclusive".into(),
                        LeaseMode::Shared => "Shared".into(),
                    },
                    granted: granted.is_some(),
                }
            })
            .collect();
        rows.sort_by_key(|row| row.id);
        writer.sync_all(pages, &LeaseUiState { entries: rows });
    }

    #[derive(Component)]
    struct LeaseEntry(u32);

    #[derive(Resource)]
    struct NextLeaseId(u32);

    #[contract(Default, Eq)]
    struct LeaseRow {
        id: u32,
        label: String,
        mode: String,
        granted: bool,
    }

    #[ui_state(Default, Eq)]
    struct LeaseUiState {
        entries: Vec<LeaseRow>,
    }

    #[ui_event(Eq)]
    struct SpawnLeaseEvent {
        exclusive: bool,
    }

    #[ui_event(Eq)]
    struct ReleaseLeaseEvent {
        id: u32,
    }
}
