#[derive(PartialEq)]
pub struct CuratedExample {
    pub target: &'static str,
    pub name: &'static str,
    pub summary_key: &'static str,
    pub screenshot: &'static str,
    pub alt: &'static str,
}

pub struct CrateRow {
    pub name: &'static str,
    pub owns_key: &'static str,
    pub when_key: &'static str,
}

pub struct PrimitiveRow {
    pub primitive: &'static str,
    pub role: &'static str,
    pub react_equiv: &'static str,
}

pub const CLI_QUICKSTART: &str = "vmux new my_app --template desktop\ncd my_app\nvmux serve";

pub const CLI_DEV_LOOP: &str = "vmux new my_app --template desktop\nvmux serve --root my_app\nvmux bundle --platform macos\nvmux dx test sdk\nvmux dx demo --validate-only";

pub const DESKTOP_APP_CODE: &str = r#"use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::prelude::*;

#[component]
fn HomePage() -> Element {
    rsx! { main { h1 { "Hello from Vmux SDK" } } }
}

static HOME: Page = Page::pane("app://home/", HomePage)
    .titled("My App");

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(
                WindowHostConfig::new("My App")
                    .size(960, 640)
                    .page(&HOME),
            )),
            CounterPlugin,
        ))
        .run();
}"#;

pub const PURE_DATA_ECS_CODE: &str = r#"#[derive(Component, Default)]
pub struct NoteDocument {
    pub path: String,
    pub body: String,
    pub dirty: bool,
}

#[derive(Message, Clone)]
pub struct LoadNoteRequest {
    pub entity: Entity,
    pub path: String,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum NotesPhase {
    Intake,
    Sync,
    Project,
}

pub struct NotesPlugin;

impl Plugin for NotesPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LoadNoteRequest>()
            .add_plugins(IoTaskPlugin::<NoteLoaded>::default())
            .configure_sets(
                Update,
                (NotesPhase::Intake, NotesPhase::Sync, NotesPhase::Project).chain(),
            )
            .add_systems(Update, spawn_load_tasks.in_set(NotesPhase::Intake))
            .add_systems(Update, apply_loaded_notes.in_set(NotesPhase::Sync))
            .add_systems(Update, project_note_state.in_set(NotesPhase::Project));
    }
}

fn spawn_load_tasks(
    mut requests: MessageReader<LoadNoteRequest>,
    runtime: Res<TokioRuntime>,
    mut commands: Commands,
) {
    for req in requests.read() {
        let path = req.path.clone();
        let task = runtime.spawn(async move { driver::read_note(path).await });
        commands.entity(req.entity).insert(IoTask::new(task));
    }
}

mod driver {
    pub async fn read_note(path: String) -> std::io::Result<String> {
        tokio::fs::read_to_string(path).await
    }
}"#;

pub const IPC_CONTRACT_CODE: &str = r#"#[derive(Component, Default)]
struct CounterValue {
    count: i32,
    effect_version: u64,
}

#[ui_state(Default, Eq, patch = CounterPatch)]
struct CounterUiState {
    count: i32,
    focus_version: u64,
}

#[ui_state_patch]
enum CounterPatch {
    Count(i32),
    FocusInput(u64),
}

#[ui_event(Eq)]
struct CounterDelta {
    delta: i32,
}

static COUNTER_PAGE: Page = Page::pane("app://counter/", CounterPageView)
    .titled("Counter")
    .with_permissions(&[CounterUiState::PERMISSION, CounterDelta::PERMISSION]);

struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, CounterDelta>::default())
            .add_observer(apply_delta);
    }
}

fn apply_delta(
    trigger: On<UiEvent<CounterDelta>>,
    mut counters: Query<&mut CounterValue>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    let page = trigger.event().page;
    let Ok(mut value) = counters.get_mut(page) else {
        return;
    };
    value.count += trigger.event().delta;
    value.effect_version += 1;
    writer.push(
        page,
        CounterUiState {
            count: value.count,
            focus_version: value.effect_version,
        },
    );
}

#[component]
fn CounterPageView() -> Element {
    let binding = use_ui_state::<CounterUiState>();
    let state = binding.state.read();
    rsx! {
        button {
            onclick: move |_| { let _ = send_ui_event(&CounterDelta { delta: 1 }); },
            "Count: {state.count}"
        }
    }
}"#;

pub const FEATURE_RON_CODE: &str = r#"(
    id: "changelog",
    pages: [
        (
            url: "vmux://changelog/",
            title: "Changelog",
            title_message_id: "changelog-title",
            permissions: ["PageReady", "ThemeUiState", "ChangelogUiState"],
        ),
    ],
    commands: [
        (
            id: "open_changelog",
            label: "Open Changelog",
            shortcuts: [
                (shortcut: Direct("Super+Shift+g"), when: None),
                (shortcut: Chord("Ctrl+b, g"), when: None),
            ],
            mcp: Some((
                description: "Open the changelog preview pane.",
                allow_agent: true,
            )),
        ),
    ],
    workflows: [
        (
            id: "page-note",
            slash: "changelog",
            title: "Draft release notes",
            surfaces: [PaneAgentMenu, SlashCommand],
            prompt: "Summarize merged PRs since the latest tag into a Knowledge note.",
            tools: ["git_log", "list_knowledge", "patch_knowledge"],
        ),
    ],
    tools: [
        (
            name: "generate_changelog",
            description: "Summarize merged PRs since a git tag.",
            input_schema: (
                type: Object,
                properties: {
                    "since_tag": (type: String, description: Some("Base git tag")),
                },
                required: ["since_tag"],
            ),
        ),
    ],
    cli: Some((
        commands: [(id: "open_changelog", name: "changelog")],
    )),
    demos: [
        (
            slug: "changelog",
            category: Developers,
            tags: ["git", "release", "changelog"],
            title: "Draft release notes from merged PRs",
            lead: "Generate grouped release notes directly inside Knowledge.",
            prompt: "/changelog Draft release notes since v0.0.35",
            chapters: [
                (title: "Run /changelog", detail: "Invoke the custom slash workflow."),
                (title: "Inspect generated note", detail: "Review the Markdown diff beside Git."),
            ],
        ),
    ],
)"#;

pub const FEATURE_PLUGIN_CODE: &str = r#"#[vmux_feature::feature(manifest = "src/feature.ron")]
pub struct ChangelogFeature;

pub struct ChangelogPlugin;

impl Plugin for ChangelogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<ChangelogFeature>::default())
            .add_observer(on_open_changelog);
    }
}

fn on_open_changelog(
    trigger: On<CommandRequested<OpenChangelog>>,
    mut commands: Commands,
) {
    commands.trigger(OpenPageRequest::new("vmux://changelog/"));
}"#;

pub const HEADLESS_TEST_CODE: &str = r#"#[test]
fn counter_event_updates_ecs_and_emits_ui_state_headlessly() {
    let mut app = App::new();
    app.insert_resource(Clock::fake(1_760_000_000_000))
        .add_plugins((
            MinimalPlugins,
            WindowHostPlugin::new(
                WindowHostConfig::new("Test")
                    .page(&COUNTER_PAGE)
                    .headless(),
            ),
            CounterPlugin,
        ));
    app.update();

    let page = app
        .world_mut()
        .query_filtered::<Entity, With<HostedPage>>()
        .single(app.world())
        .unwrap();

    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        "app://counter/",
        UiIpcAuthority::default(),
        &CounterDelta { delta: 3 },
    ));
    app.update();

    let value = app.world().get::<CounterValue>(page).unwrap();
    assert_eq!(value.count, 3);
}"#;

pub const PRIMITIVE_ROWS: &[PrimitiveRow] = &[
    PrimitiveRow {
        primitive: "Entity",
        role: "Stable identity for a pane, document, session, or async operation",
        react_equiv: "Record ID / tree node",
    },
    PrimitiveRow {
        primitive: "Component",
        role: "Pure canonical domain data attached to an entity",
        react_equiv: "Normalized store slice",
    },
    PrimitiveRow {
        primitive: "Resource",
        role: "Truly global runtime facts (Clock, Settings, TokioRuntime)",
        react_equiv: "App-level context",
    },
    PrimitiveRow {
        primitive: "System / Observer",
        role: "Private Bevy function owning transitions, queues, and retries",
        react_equiv: "Reducer / command handler",
    },
    PrimitiveRow {
        primitive: "Message / EntityEvent",
        role: "Typed domain intent or lifecycle notification across plugins",
        react_equiv: "Dispatched action",
    },
    PrimitiveRow {
        primitive: "#[ui_state]",
        role: "Read-only rkyv snapshot or delta patch projected Host → UI",
        react_equiv: "Selector / view props",
    },
    PrimitiveRow {
        primitive: "#[ui_event]",
        role: "Permission-gated user intent sent UI → Host",
        react_equiv: "Mutation callback",
    },
    PrimitiveRow {
        primitive: "src/driver/",
        role: "Stateless Input → Output IO/FFI boundary woken via Waker",
        react_equiv: "Isolated side-effect service",
    },
];

pub const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        summary_key: "dx-ex-desktop",
        screenshot: "/screenshots/feature-ui-gallery.png",
        alt: "Native macOS Desktop declarative Dioxus UI built with Bevy ECS and Vmux SDK",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        summary_key: "dx-ex-web",
        screenshot: "/screenshots/browser-shared.png",
        alt: "SSR and hydrated Web target rendered in Chromium",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        summary_key: "dx-ex-tui",
        screenshot: "/screenshots/layout-panes.png",
        alt: "Multi-pane layout and zero-flicker terminal UI powered by FlexPlugin and vmux_tui_dom",
    },
    CuratedExample {
        target: "Mobile",
        name: "mobile",
        summary_key: "dx-ex-mobile",
        screenshot: "/screenshots/feature-simulator.png",
        alt: "iOS client sharing the exact same ECS UiState and UiEvent contracts inside Vmux Simulator",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        summary_key: "dx-ex-service",
        screenshot: "/screenshots/containers-vm.png",
        alt: "Headless Tokio and HTTP service daemon running beside live containers",
    },
];

pub const SDK_CRATES: &[CrateRow] = &[
    CrateRow {
        name: "vmux_sdk",
        owns_key: "fw-crate-sdk-owns",
        when_key: "fw-crate-sdk-when",
    },
    CrateRow {
        name: "vmux_ecs",
        owns_key: "fw-crate-ecs-owns",
        when_key: "fw-crate-ecs-when",
    },
    CrateRow {
        name: "vmux_api",
        owns_key: "fw-crate-api-owns",
        when_key: "fw-crate-api-when",
    },
    CrateRow {
        name: "vmux_feature",
        owns_key: "fw-crate-feature-owns",
        when_key: "fw-crate-feature-when",
    },
    CrateRow {
        name: "vmux_page",
        owns_key: "fw-crate-page-owns",
        when_key: "fw-crate-page-when",
    },
    CrateRow {
        name: "vmux_window",
        owns_key: "fw-crate-window-owns",
        when_key: "fw-crate-window-when",
    },
    CrateRow {
        name: "vmux_ui",
        owns_key: "fw-crate-ui-owns",
        when_key: "fw-crate-ui-when",
    },
    CrateRow {
        name: "vmux_job",
        owns_key: "fw-crate-job-owns",
        when_key: "fw-crate-job-when",
    },
    CrateRow {
        name: "vmux_tui_dom",
        owns_key: "fw-crate-tui-owns",
        when_key: "fw-crate-tui-when",
    },
    CrateRow {
        name: "vmux_dx",
        owns_key: "fw-crate-dx-owns",
        when_key: "fw-crate-dx-when",
    },
];
