use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::channel::{
    AsyncChannelPlugin, ChannelClosed, ChannelReceived, ChannelSender, MessageSender, SpawnSender,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves bridging background threads into ECS via bounded messages, entity spawns,
// and per-entity streams with automatic close detection.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: AsyncChannelPlugin").into(),
        width: 820,
        height: 560,
        startup_page: Some(&CHANNEL_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            AsyncChannelPlugin::message::<LogLine>().bounded(8),
            AsyncChannelPlugin::spawn::<IncomingJob>(),
            AsyncChannelPlugin::<String>::default(),
            ChannelExamplePlugin,
        ))
        .run();
}

static CHANNEL_PAGE: Page = Page {
    url: "app://primitive-async-channel/",
    component: ChannelView,
    title: "Async Channels",
    permissions: &[
        ChannelUiState::PERMISSION,
        SendLogEvent::PERMISSION,
        SpawnJobEvent::PERMISSION,
        SendChunkEvent::PERMISSION,
        ToggleStreamEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct ChannelExamplePlugin;

impl Plugin for ChannelExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            ChannelUiState,
            (
                SendLogEvent,
                SpawnJobEvent,
                SendChunkEvent,
                ToggleStreamEvent,
            ),
        >::default())
            .init_resource::<ChannelLedger>()
            .add_systems(Startup, seed_channels)
            .add_observer(on_send_log)
            .add_observer(on_spawn_job)
            .add_observer(on_send_chunk)
            .add_observer(on_toggle_stream)
            .add_observer(on_chunk_received)
            .add_systems(Update, (collect_logs, collect_jobs, publish_state).chain());
    }
}

#[component]
fn ChannelView() -> Element {
    let binding = use_ui_state::<ChannelUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "AsyncChannelPlugin" }
                p { class: "text-xs text-zinc-400",
                    "Streams messages (MessageSender), entity spawns (SpawnSender), and entity-bound chunks (AsyncChannel) from background threads."
                }
            }
            div { class: "flex flex-wrap items-center gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SendLogEvent {});
                    },
                    "Send Log Message"
                }
                button {
                    class: "rounded-lg bg-emerald-600 hover:bg-emerald-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnJobEvent {});
                    },
                    "Spawn Job Entity"
                }
                button {
                    class: if state.stream_closed {
                        "rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-500 cursor-not-allowed"
                    } else {
                        "rounded-lg bg-amber-600 hover:bg-amber-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer"
                    },
                    disabled: state.stream_closed,
                    onclick: move |_| {
                        let _ = send_ui_event(&SendChunkEvent {});
                    },
                    "Send Stream Chunk"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ToggleStreamEvent {});
                    },
                    if state.stream_closed { "Reopen Stream" } else { "Drop Sender (Close)" }
                }
            }
            div { class: "grid grid-cols-3 gap-4",
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Message Channel" }
                    ul { class: "space-y-1.5 text-xs font-mono text-blue-300",
                        for line in state.logs {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{line}" }
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Spawn Channel" }
                    ul { class: "space-y-1.5 text-xs font-mono text-emerald-300",
                        for job in state.jobs {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "IncomingJob({job})" }
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    div { class: "flex items-center justify-between",
                        h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Entity Stream" }
                        span {
                            class: if state.stream_closed {
                                "rounded-full bg-red-600/25 border border-red-500/40 px-2 py-0.5 text-[11px] font-medium text-red-300"
                            } else {
                                "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2 py-0.5 text-[11px] font-medium text-emerald-300"
                            },
                            if state.stream_closed { "ChannelClosed" } else { "Open" }
                        }
                    }
                    ul { class: "space-y-1.5 text-xs font-mono text-amber-300",
                        for chunk in state.chunks {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{chunk}" }
                        }
                    }
                }
            }
        }
    }
}

fn seed_channels(
    logs: Res<MessageSender<LogLine>>,
    spawns: Res<SpawnSender<IncomingJob>>,
    mut ledger: ResMut<ChannelLedger>,
    mut commands: Commands,
) {
    let (stream_tx, stream_rx) = ChannelSender::<String>::unbounded();
    let worker = commands.spawn((StreamWorker, stream_rx)).id();
    ledger.worker = Some(worker);
    ledger.stream_tx = Some(stream_tx.clone());
    ledger.next_seq = 2;

    let logs = logs.clone();
    let spawns = spawns.clone();
    std::thread::spawn(move || {
        let _ = logs.send(LogLine("worker started".into()));
        let _ = spawns.send(IncomingJob(1));
        let _ = stream_tx.send("chunk-1".into());
    });
}

fn on_send_log(
    _trigger: On<UiEvent<SendLogEvent>>,
    logs: Res<MessageSender<LogLine>>,
    mut ledger: ResMut<ChannelLedger>,
) {
    let seq = ledger.next_seq;
    ledger.next_seq += 1;
    let logs = logs.clone();
    std::thread::spawn(move || {
        let _ = logs.send(LogLine(format!("bg log #{seq}")));
    });
}

fn on_spawn_job(
    _trigger: On<UiEvent<SpawnJobEvent>>,
    spawns: Res<SpawnSender<IncomingJob>>,
    mut ledger: ResMut<ChannelLedger>,
) {
    let seq = ledger.next_seq;
    ledger.next_seq += 1;
    let spawns = spawns.clone();
    std::thread::spawn(move || {
        let _ = spawns.send(IncomingJob(seq));
    });
}

fn on_send_chunk(_trigger: On<UiEvent<SendChunkEvent>>, mut ledger: ResMut<ChannelLedger>) {
    let Some(tx) = ledger.stream_tx.clone() else {
        return;
    };
    let seq = ledger.next_seq;
    ledger.next_seq += 1;
    std::thread::spawn(move || {
        let _ = tx.send(format!("chunk-{seq}"));
    });
}

// Dropping the sender causes AsyncChannelPlugin to insert ChannelClosed<String> on the entity.
fn on_toggle_stream(
    _trigger: On<UiEvent<ToggleStreamEvent>>,
    mut ledger: ResMut<ChannelLedger>,
    mut commands: Commands,
) {
    if ledger.stream_tx.take().is_some() {
        return;
    }
    if let Some(worker) = ledger.worker.take() {
        commands.entity(worker).despawn();
    }
    let (stream_tx, stream_rx) = ChannelSender::<String>::unbounded();
    let worker = commands.spawn((StreamWorker, stream_rx)).id();
    ledger.worker = Some(worker);
    ledger.stream_tx = Some(stream_tx);
    ledger.chunks.clear();
}

fn collect_logs(mut reader: MessageReader<LogLine>, mut ledger: ResMut<ChannelLedger>) {
    for line in reader.read() {
        ledger.logs.push(line.0.clone());
    }
}

fn collect_jobs(jobs: Query<&IncomingJob, Added<IncomingJob>>, mut ledger: ResMut<ChannelLedger>) {
    for job in &jobs {
        ledger.jobs.push(job.0);
    }
}

fn on_chunk_received(mut trigger: On<ChannelReceived<String>>, mut ledger: ResMut<ChannelLedger>) {
    if let Some(chunk) = trigger.event_mut().item.take() {
        ledger.chunks.push(chunk);
    }
}

fn publish_state(
    ledger: Res<ChannelLedger>,
    closed: Query<(), (With<StreamWorker>, With<ChannelClosed<String>>)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ChannelUiState>,
) {
    writer.sync_all(
        pages,
        &ChannelUiState {
            logs: ledger.logs.clone(),
            jobs: ledger.jobs.clone(),
            chunks: ledger.chunks.clone(),
            stream_closed: !closed.is_empty(),
        },
    );
}

#[derive(Message, Clone, Debug)]
struct LogLine(String);

#[derive(Component, Clone, Debug)]
struct IncomingJob(u32);

#[derive(Component)]
struct StreamWorker;

#[derive(Resource, Default)]
struct ChannelLedger {
    worker: Option<Entity>,
    stream_tx: Option<ChannelSender<String>>,
    next_seq: u32,
    logs: Vec<String>,
    jobs: Vec<u32>,
    chunks: Vec<String>,
}

#[ui_state(Default, Eq)]
struct ChannelUiState {
    logs: Vec<String>,
    jobs: Vec<u32>,
    chunks: Vec<String>,
    stream_closed: bool,
}

#[ui_event(Eq)]
struct SendLogEvent {}

#[ui_event(Eq)]
struct SpawnJobEvent {}

#[ui_event(Eq)]
struct SendChunkEvent {}

#[ui_event(Eq)]
struct ToggleStreamEvent {}
