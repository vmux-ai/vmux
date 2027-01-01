use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use dioxus::prelude::*;
use vmux_app::flex::{Direction, LogicalComputedNode, UiRect, Val};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves renderer-independent flexbox layout computation (Taffy-backed) for desktop, TUI,
// or headless geometry by writing HiDPI-aware ComputedNode rects onto ECS entities.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: FlexPlugin").into(),
        width: 760,
        height: 540,
        startup_page: Some(&FLEX_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            FlexExamplePlugin,
        ))
        .run();
}

static FLEX_PAGE: Page = Page {
    url: "app://primitive-flex/",
    component: FlexView,
    title: "Flex Geometry",
    permissions: &[FlexUiState::PERMISSION, UpdateFlexEvent::PERMISSION],
    ..Page::DEFAULT
};

struct FlexExamplePlugin;

impl Plugin for FlexExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<FlexUiState, UpdateFlexEvent>::default())
            .insert_resource(FlexSettings {
                row: true,
                sidebar_px: 200,
                padding_px: 10,
                scale_factor: 2,
            })
            .add_systems(Startup, seed_layout)
            .add_observer(on_update_flex)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn FlexView() -> Element {
    let binding = use_ui_state::<FlexUiState>();
    let state = binding.state.read().clone();
    let preview_dir = if state.row {
        "flex flex-row gap-2 h-44"
    } else {
        "flex flex-col gap-2 h-48"
    };
    let sidebar_class = if state.row {
        match state.sidebar_px {
            140 => {
                "w-28 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex flex-col justify-between"
            }
            280 => {
                "w-56 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex flex-col justify-between"
            }
            _ => {
                "w-40 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex flex-col justify-between"
            }
        }
    } else {
        match state.sidebar_px {
            140 => {
                "h-16 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex items-center justify-between"
            }
            280 => {
                "h-28 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex items-center justify-between"
            }
            _ => {
                "h-20 rounded-lg border border-blue-500/60 bg-blue-950/50 p-3 flex items-center justify-between"
            }
        }
    };
    let pad_class = match state.padding_px {
        0 => "rounded-lg border border-zinc-800 bg-zinc-900 p-0",
        24 => "rounded-lg border border-zinc-800 bg-zinc-900 p-6",
        _ => "rounded-lg border border-zinc-800 bg-zinc-900 p-3",
    };
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "FlexPlugin — Headless Flexbox Solver" }
                p { class: "text-xs text-zinc-400",
                    "Evaluates a 1200×800 physical LayoutContext into logical ComputedNode sizes without coupling to a renderer."
                }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: {
                        let next_row = !state.row;
                        let sidebar_px = state.sidebar_px;
                        let padding_px = state.padding_px;
                        let scale_factor = state.scale_factor;
                        move |_| {
                            let _ = send_ui_event(&UpdateFlexEvent {
                                row: next_row,
                                sidebar_px,
                                padding_px,
                                scale_factor,
                            });
                        }
                    },
                    if state.row { "Direction: Row" } else { "Direction: Column" }
                }
                for size in [140_u32, 200, 280] {
                    button {
                        class: if state.sidebar_px == size {
                            "rounded-lg border border-blue-500 bg-blue-950/50 px-3 py-2 text-xs font-medium text-blue-200 cursor-pointer"
                        } else {
                            "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-xs font-medium text-zinc-200 cursor-pointer"
                        },
                        onclick: {
                            let row = state.row;
                            let padding_px = state.padding_px;
                            let scale_factor = state.scale_factor;
                            move |_| {
                                let _ = send_ui_event(&UpdateFlexEvent {
                                    row,
                                    sidebar_px: size,
                                    padding_px,
                                    scale_factor,
                                });
                            }
                        },
                        "Sidebar {size}px"
                    }
                }
                for pad in [0_u32, 10, 24] {
                    button {
                        class: if state.padding_px == pad {
                            "rounded-lg border border-emerald-500 bg-emerald-950/50 px-3 py-2 text-xs font-medium text-emerald-200 cursor-pointer"
                        } else {
                            "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-xs font-medium text-zinc-200 cursor-pointer"
                        },
                        onclick: {
                            let row = state.row;
                            let sidebar_px = state.sidebar_px;
                            let scale_factor = state.scale_factor;
                            move |_| {
                                let _ = send_ui_event(&UpdateFlexEvent {
                                    row,
                                    sidebar_px,
                                    padding_px: pad,
                                    scale_factor,
                                });
                            }
                        },
                        "Pad {pad}px"
                    }
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: {
                        let row = state.row;
                        let sidebar_px = state.sidebar_px;
                        let padding_px = state.padding_px;
                        let next_scale = if state.scale_factor == 2 { 1 } else { 2 };
                        move |_| {
                            let _ = send_ui_event(&UpdateFlexEvent {
                                row,
                                sidebar_px,
                                padding_px,
                                scale_factor: next_scale,
                            });
                        }
                    },
                    "Scale: {state.scale_factor}x"
                }
            }
            div { class: pad_class,
                div { class: preview_dir,
                    div { class: sidebar_class,
                        span { class: "text-xs font-semibold text-blue-200", "Sidebar (fixed)" }
                        span { class: "text-xs font-mono text-blue-300", "{state.sidebar_logical}" }
                    }
                    div { class: "flex-1 rounded-lg border border-emerald-500/60 bg-emerald-950/40 p-3 flex flex-col justify-between",
                        span { class: "text-xs font-semibold text-emerald-200", "Content (flex_grow: 1)" }
                        span { class: "text-xs font-mono text-emerald-300", "{state.content_logical}" }
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 grid grid-cols-3 gap-4 text-xs",
                div {
                    div { class: "text-zinc-400", "LayoutContext (physical)" }
                    div { class: "font-mono text-zinc-100 mt-1", "1200 × 800 @ {state.scale_factor}.0x" }
                }
                div {
                    div { class: "text-zinc-400", "Sidebar Logical Size" }
                    div { class: "font-mono text-blue-300 mt-1", "{state.sidebar_logical}" }
                }
                div {
                    div { class: "text-zinc-400", "Content Logical Size" }
                    div { class: "font-mono text-emerald-300 mt-1", "{state.content_logical}" }
                }
            }
        }
    }
}

fn seed_layout(settings: Res<FlexSettings>, mut commands: Commands) {
    let viewport = commands
        .spawn((
            DemoViewport,
            LayoutContext {
                physical_size: Vec2::new(1200.0, 800.0),
                scale_factor: settings.scale_factor as f32,
            },
        ))
        .id();
    commands.spawn((
        DemoFlexRoot,
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: Direction::Row,
            padding: UiRect::from(Val::Px(settings.padding_px as f32)),
            ..Default::default()
        },
        Viewport(viewport),
        children![
            (
                DemoSidebar,
                Node {
                    width: Val::Px(settings.sidebar_px as f32),
                    height: Val::Percent(100.0),
                    flex_shrink: 0.0,
                    ..Default::default()
                },
            ),
            (
                DemoContent,
                Node {
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    ..Default::default()
                },
            ),
        ],
    ));
}

type RootNodeFilter = (
    With<DemoFlexRoot>,
    Without<DemoSidebar>,
    Without<DemoContent>,
);
type SidebarNodeFilter = (
    With<DemoSidebar>,
    Without<DemoFlexRoot>,
    Without<DemoContent>,
);
type ContentNodeFilter = (
    With<DemoContent>,
    Without<DemoFlexRoot>,
    Without<DemoSidebar>,
);

// Updates Node styles and LayoutContext so FlexPlugin recomputes ComputedNode on the next frame.
fn on_update_flex(
    trigger: On<UiEvent<UpdateFlexEvent>>,
    mut settings: ResMut<FlexSettings>,
    mut viewports: Query<&mut LayoutContext, With<DemoViewport>>,
    mut roots: Query<&mut Node, RootNodeFilter>,
    mut sidebars: Query<&mut Node, SidebarNodeFilter>,
    mut contents: Query<&mut Node, ContentNodeFilter>,
) {
    let event = trigger.event();
    settings.row = event.row;
    settings.sidebar_px = event.sidebar_px;
    settings.padding_px = event.padding_px;
    settings.scale_factor = event.scale_factor;

    if let Ok(mut ctx) = viewports.single_mut() {
        ctx.scale_factor = event.scale_factor as f32;
    }
    if let Ok(mut root) = roots.single_mut() {
        root.flex_direction = if event.row {
            Direction::Row
        } else {
            Direction::Column
        };
        root.padding = UiRect::from(Val::Px(event.padding_px as f32));
    }
    if let Ok(mut sidebar) = sidebars.single_mut() {
        if event.row {
            sidebar.width = Val::Px(event.sidebar_px as f32);
            sidebar.height = Val::Percent(100.0);
        } else {
            sidebar.width = Val::Percent(100.0);
            sidebar.height = Val::Px(event.sidebar_px as f32);
        }
    }
    if let Ok(mut content) = contents.single_mut() {
        content.width = if event.row {
            Val::Auto
        } else {
            Val::Percent(100.0)
        };
        content.height = if event.row {
            Val::Percent(100.0)
        } else {
            Val::Auto
        };
    }
}

fn publish_state(
    settings: Res<FlexSettings>,
    sidebar: Query<&ComputedNode, With<DemoSidebar>>,
    content: Query<&ComputedNode, With<DemoContent>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<FlexUiState>,
) {
    let format_node = |computed: Option<&ComputedNode>| -> String {
        computed
            .map(|node| {
                let size = LogicalComputedNode::from(node).0.size;
                format!("{:.0} × {:.0} px", size.x, size.y)
            })
            .unwrap_or_else(|| "computing...".into())
    };
    writer.sync_all(
        pages,
        &FlexUiState {
            row: settings.row,
            sidebar_px: settings.sidebar_px,
            padding_px: settings.padding_px,
            scale_factor: settings.scale_factor,
            sidebar_logical: format_node(sidebar.single().ok()),
            content_logical: format_node(content.single().ok()),
        },
    );
}

#[derive(Component)]
struct DemoViewport;

#[derive(Component)]
struct DemoFlexRoot;

#[derive(Component)]
struct DemoSidebar;

#[derive(Component)]
struct DemoContent;

#[derive(Resource)]
struct FlexSettings {
    row: bool,
    sidebar_px: u32,
    padding_px: u32,
    scale_factor: u32,
}

#[ui_state(Default, Eq)]
struct FlexUiState {
    row: bool,
    sidebar_px: u32,
    padding_px: u32,
    scale_factor: u32,
    sidebar_logical: String,
    content_logical: String,
}

#[ui_event(Eq)]
struct UpdateFlexEvent {
    row: bool,
    sidebar_px: u32,
    padding_px: u32,
    scale_factor: u32,
}
