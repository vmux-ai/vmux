use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::knowledge::{
    KnowledgeGraph, KnowledgeGraphPlugin, KnowledgeIndex, LiveKnowledge, MaterializeKnowledge,
    RawSnapshot,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Seed a temporary markdown vault and launch the knowledge graph search UI.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_path_buf();
    std::fs::create_dir_all(root.join("notes")).unwrap();
    std::fs::write(
        root.join("notes/architecture.md"),
        "---\ntitle: ECS Architecture\naliases: [Arch]\n---\n\n# Overview\n\nCanonical ECS owns state.\n",
    )
    .unwrap();
    let guide_path = root.join("notes/guide.md");
    std::fs::write(
        &guide_path,
        "# Guide\n\nRead [[Arch#Overview|the architecture]] and [[Missing Page]].\n",
    )
    .unwrap();
    let initial_snapshot = Some(RawSnapshot::capture(&root).unwrap());

    let mut config = DesktopConfig {
        title: ("Vmux Knowledge").into(),
        width: 760,
        height: 520,
        startup_page: Some(&KNOWLEDGE_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(KnowledgeDemoVault {
            _temp: temp,
            root,
            guide_path,
            query: String::new(),
            initial_snapshot,
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            KnowledgeGraphPlugin,
            KnowledgeDemoPlugin,
        ))
        .run();
}

static KNOWLEDGE_PAGE: Page = Page {
    url: "app://feature-knowledge/",
    component: KnowledgePageView,
    title: "Knowledge",
    permissions: &[
        KnowledgeUiState::PERMISSION,
        SearchKnowledgeEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Materializes the vault snapshot into KnowledgeGraphPlugin and syncs search hits to the UI.
struct KnowledgeDemoPlugin;

impl Plugin for KnowledgeDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<KnowledgeUiState, SearchKnowledgeEvent>::default())
            .add_systems(Startup, materialize_vault)
            .add_observer(handle_search)
            .add_systems(Update, publish_knowledge);
    }
}

#[component]
fn KnowledgePageView() -> Element {
    let binding = use_ui_state::<KnowledgeUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Knowledge Graph (vmux_knowledge)" }
            p { class: "text-sm text-zinc-400", "Backlinks to Architecture: {state.backlink_count}" }
            input {
                class: "w-full rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                value: "{state.query}",
                placeholder: "Search notes (default: Canonical ECS)",
                oninput: move |event| {
                    let _ = send_ui_event(&SearchKnowledgeEvent { query: event.value() });
                },
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Search Results" }
            ul { class: "divide-y divide-zinc-800 text-sm",
                for hit in state.hits {
                    li { class: "py-2", "{hit.title} — {hit.path}" }
                }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Broken Wikilinks" }
            ul { class: "divide-y divide-zinc-800 text-sm font-mono text-zinc-300",
                for broken in state.broken_links {
                    li { class: "py-2", "[[{broken}]]" }
                }
            }
        }
    }
}

fn materialize_vault(mut demo: ResMut<KnowledgeDemoVault>, mut commands: Commands) {
    let owner = commands
        .spawn((KnowledgeIndex::default(), LiveKnowledge))
        .id();
    if let Some(snapshot) = demo.initial_snapshot.take() {
        commands.trigger(MaterializeKnowledge {
            entity: owner,
            snapshot,
        });
    }
}

fn handle_search(trigger: On<UiEvent<SearchKnowledgeEvent>>, mut demo: ResMut<KnowledgeDemoVault>) {
    demo.query = trigger.event().query.clone();
}

// Queries backlinks, broken links, and full-text hits from the live knowledge index.
fn publish_knowledge(
    owners: Query<Entity, With<LiveKnowledge>>,
    demo: Res<KnowledgeDemoVault>,
    graph: KnowledgeGraph,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<KnowledgeUiState>,
) {
    let Some(owner) = owners.iter().next() else {
        return;
    };
    let resolved = graph.resolve(owner, &demo.guide_path, "Arch", Some("Overview"));
    let backlink_count = if resolved.exists {
        graph.backlinks(owner, &resolved.path).len()
    } else {
        0
    };
    let broken_links: Vec<String> = graph
        .broken_links(owner, &demo.guide_path)
        .into_iter()
        .map(|link| link.target)
        .collect();
    let query = if demo.query.trim().is_empty() {
        "Canonical ECS"
    } else {
        demo.query.trim()
    };
    let hits: Vec<SearchHitRow> = graph
        .search(owner, query, 10)
        .into_iter()
        .map(|hit| SearchHitRow {
            title: hit.title,
            path: hit
                .path
                .strip_prefix(&demo.root)
                .unwrap_or(&hit.path)
                .display()
                .to_string(),
        })
        .collect();
    writer.sync_all(
        pages,
        &KnowledgeUiState {
            query: demo.query.clone(),
            backlink_count,
            broken_links,
            hits,
        },
    );
}

#[contract(Default, Eq)]
struct SearchHitRow {
    title: String,
    path: String,
}

#[ui_state(Default, Eq)]
struct KnowledgeUiState {
    query: String,
    backlink_count: usize,
    broken_links: Vec<String>,
    hits: Vec<SearchHitRow>,
}

#[ui_event(Eq)]
struct SearchKnowledgeEvent {
    query: String,
}

#[derive(Resource)]
struct KnowledgeDemoVault {
    _temp: tempfile::TempDir,
    root: PathBuf,
    guide_path: PathBuf,
    query: String,
    initial_snapshot: Option<RawSnapshot>,
}
