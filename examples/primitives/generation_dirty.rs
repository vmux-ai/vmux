use bevy_app::PostUpdate;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{
    AtGeneration, Dirty, DirtyPlugin, DirtySet, Generation, GenerationOps, GenerationPlugin,
    OperationBundle, OperationState, Stale,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves stale async-work races (marking older in-flight jobs Stale on edit) and avoids
// redundant derived-view recalculation by projecting only Dirty entities.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: Generation & Dirty").into(),
        width: 720,
        height: 520,
        startup_page: Some(&GEN_DIRTY_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            GenerationPlugin::<DocEpoch>::default(),
            DirtyPlugin::<OutlineView>::default(),
            GenDirtyExamplePlugin,
        ))
        .run();
}

static GEN_DIRTY_PAGE: Page = Page {
    url: "app://primitive-generation-dirty/",
    component: GenDirtyView,
    title: "Generation & Dirty",
    permissions: &[
        GenDirtyUiState::PERMISSION,
        EditDocumentEvent::PERMISSION,
        SpawnIndexOpEvent::PERMISSION,
        PruneStaleEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct GenDirtyExamplePlugin;

impl Plugin for GenDirtyExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            GenDirtyUiState,
            (EditDocumentEvent, SpawnIndexOpEvent, PruneStaleEvent),
        >::default())
            .add_systems(Startup, seed_document)
            .add_systems(
                PostUpdate,
                project_outline.before(DirtySet::of::<OutlineView>()),
            )
            .add_observer(on_edit)
            .add_observer(on_spawn_op)
            .add_observer(on_prune_stale)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn GenDirtyView() -> Element {
    let binding = use_ui_state::<GenDirtyUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "GenerationPlugin & DirtyPlugin" }
                p { class: "text-xs text-zinc-400",
                    "Editing the document advances Generation<DocEpoch> (marking older ops Stale) and inserts Dirty<OutlineView> to re-run the Outline projection once."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 grid grid-cols-3 gap-4",
                div {
                    div { class: "text-xs text-zinc-400", "Document Title" }
                    div { class: "text-sm font-medium text-zinc-100 mt-1", "{state.title}" }
                }
                div {
                    div { class: "text-xs text-zinc-400", "Projected Outline" }
                    div { class: "text-sm font-mono text-blue-300 mt-1", "{state.outline}" }
                }
                div {
                    div { class: "text-xs text-zinc-400", "Current Generation" }
                    div { class: "text-sm font-mono text-emerald-300 mt-1", "v{state.generation}" }
                }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "New document title (advances epoch)",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let title = draft();
                        if !title.trim().is_empty() {
                            let _ = send_ui_event(&EditDocumentEvent { title });
                            draft.set(String::new());
                        }
                    },
                    "Edit & Advance Epoch"
                }
            }
            div { class: "flex gap-2",
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnIndexOpEvent {});
                    },
                    "+ Spawn doc.index @ v{state.generation}"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-300 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&PruneStaleEvent {});
                    },
                    "Prune Stale Ops"
                }
            }
            div { class: "space-y-2",
                for op in state.operations {
                    div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                        div { class: "flex items-center gap-3",
                            span { class: "text-sm font-mono text-zinc-200", "doc.index #{op.id}" }
                            span { class: "text-xs font-mono text-zinc-400", "captured v{op.epoch}" }
                        }
                        div { class: "flex items-center gap-2",
                            span { class: "rounded-full bg-zinc-800 px-2.5 py-0.5 text-xs text-zinc-300", "{op.state}" }
                            if op.stale {
                                span { class: "rounded-full bg-red-600/25 border border-red-500/40 px-2.5 py-0.5 text-xs font-medium text-red-300",
                                    "Stale<DocEpoch>"
                                }
                            } else {
                                span { class: "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300",
                                    "Fresh"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// Recomputes Outline only for entities currently marked Dirty<OutlineView>.
fn project_outline(mut query: Query<(&Title, &mut Outline), With<Dirty<OutlineView>>>) {
    for (title, mut outline) in &mut query {
        outline.0 = title.0.to_uppercase();
    }
}

fn seed_document(mut commands: Commands) {
    let epoch = Generation::<DocEpoch>::new(1);
    commands.spawn((
        DocRoot,
        epoch,
        Title("hello world".into()),
        Outline::default(),
        Dirty::<OutlineView>::new(),
        children![(
            IndexOp(1),
            OperationBundle::try_new("doc.index").unwrap().running(),
            GenerationOps(epoch).snapshot(),
        )],
    ));
    commands.insert_resource(NextOpId(2));
}

fn on_edit(
    trigger: On<UiEvent<EditDocumentEvent>>,
    mut docs: Query<(Entity, &mut Generation<DocEpoch>, &mut Title), With<DocRoot>>,
    mut commands: Commands,
) {
    let next_title = trigger.event().title.trim();
    if next_title.is_empty() {
        return;
    }
    if let Ok((doc, mut epoch, mut title)) = docs.single_mut() {
        epoch.value = epoch.value.wrapping_add(1);
        title.0 = next_title.to_string();
        commands.entity(doc).insert(Dirty::<OutlineView>::new());
    }
}

fn on_spawn_op(
    _trigger: On<UiEvent<SpawnIndexOpEvent>>,
    docs: Query<(Entity, &Generation<DocEpoch>), With<DocRoot>>,
    mut next_id: ResMut<NextOpId>,
    mut commands: Commands,
) {
    if let Ok((doc, epoch)) = docs.single() {
        let id = next_id.0;
        next_id.0 += 1;
        commands.spawn((
            IndexOp(id),
            OperationBundle::try_new("doc.index").unwrap().running(),
            ChildOf(doc),
            GenerationOps(*epoch).snapshot(),
        ));
    }
}

fn on_prune_stale(
    _trigger: On<UiEvent<PruneStaleEvent>>,
    stale_ops: Query<Entity, (With<IndexOp>, With<Stale<DocEpoch>>)>,
    mut commands: Commands,
) {
    for entity in &stale_ops {
        commands.entity(entity).despawn();
    }
}

type IndexOpQuery<'a> = (
    &'a IndexOp,
    &'a AtGeneration<DocEpoch>,
    &'a OperationState,
    Option<&'a Stale<DocEpoch>>,
);

fn publish_state(
    docs: Query<(&Title, &Outline, &Generation<DocEpoch>), With<DocRoot>>,
    ops: Query<IndexOpQuery<'_>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<GenDirtyUiState>,
) {
    let Ok((title, outline, epoch)) = docs.single() else {
        return;
    };
    let mut operations: Vec<OpRow> = ops
        .iter()
        .map(|(op, at, state, stale)| OpRow {
            id: op.0,
            epoch: at.value,
            state: format!("{state:?}"),
            stale: stale.is_some(),
        })
        .collect();
    operations.sort_by_key(|row| row.id);
    writer.sync_all(
        pages,
        &GenDirtyUiState {
            title: title.0.clone(),
            outline: outline.0.clone(),
            generation: epoch.value,
            operations,
        },
    );
}

#[derive(Clone, Copy)]
struct DocEpoch;

#[derive(Clone, Copy)]
struct OutlineView;

#[derive(Component)]
struct Title(String);

#[derive(Component, Default)]
struct Outline(String);

#[derive(Component)]
struct DocRoot;

#[derive(Component)]
struct IndexOp(u32);

#[derive(Resource)]
struct NextOpId(u32);

#[contract(Default, Eq)]
struct OpRow {
    id: u32,
    epoch: u64,
    state: String,
    stale: bool,
}

#[ui_state(Default, Eq)]
struct GenDirtyUiState {
    title: String,
    outline: String,
    generation: u64,
    operations: Vec<OpRow>,
}

#[ui_event(Eq)]
struct EditDocumentEvent {
    title: String,
}

#[ui_event(Eq)]
struct SpawnIndexOpEvent {}

#[ui_event(Eq)]
struct PruneStaleEvent {}
