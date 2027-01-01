use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationItem, AnnotationStatus, VisualRegion,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    let mut config = DesktopConfig {
        title: ("Vmux Annotations").into(),
        width: 920,
        height: 620,
        startup_page: Some(&ANNOTATION_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(AnnotationDemoStore::seeded())
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            AnnotationDemoPlugin,
        ))
        .run();
}

static ANNOTATION_PAGE: Page = Page {
    url: "app://feature-annotation/",
    component: AnnotationPageView,
    title: "Annotations",
    permissions: &[
        AnnotationDemoUiState::PERMISSION,
        AddDemoAnnotation::PERMISSION,
        ToggleDemoAnnotation::PERMISSION,
        DispatchDemoAnnotations::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct AnnotationDemoPlugin;

impl Plugin for AnnotationDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            AnnotationDemoUiState,
            (
                AddDemoAnnotation,
                ToggleDemoAnnotation,
                DispatchDemoAnnotations,
            ),
        >::default())
            .add_observer(on_add)
            .add_observer(on_toggle)
            .add_observer(on_dispatch)
            .add_systems(Update, publish);
    }
}

#[derive(Resource)]
struct AnnotationDemoStore {
    next_number: u32,
    items: Vec<AnnotationItem>,
    last_prompt: String,
    dirty: bool,
}

impl AnnotationDemoStore {
    fn seeded() -> Self {
        Self {
            next_number: 4,
            items: vec![
                AnnotationItem {
                    id: "ann-pr-1".into(),
                    number: 1,
                    space_id: "pr-review".into(),
                    anchor: AnnotationAnchor::BrowserElement {
                        url: "http://127.0.0.1:4173/dashboard".into(),
                        title: "Dashboard".into(),
                        css_selector: "[data-vmux-ref='7']".into(),
                        dom_path: "button \"Deploy now\"".into(),
                        role: "button".into(),
                        accessible_name: "Deploy now".into(),
                        text_excerpt: "Deploy now".into(),
                        region: VisualRegion {
                            x_bp: 5200,
                            y_bp: 3400,
                            width_bp: 1800,
                            height_bp: 700,
                            crop_path: Some("/tmp/crops/ann-1.png".into()),
                            context_path: None,
                        },
                    },
                    body: "Increase CTA contrast on Light theme".into(),
                    status: AnnotationStatus::Open,
                    created_at_secs: 1,
                    updated_at_secs: 1,
                },
                AnnotationItem {
                    id: "ann-pr-2".into(),
                    number: 2,
                    space_id: "pr-review".into(),
                    anchor: AnnotationAnchor::ImageRegion {
                        file_path: "design/frosted-card.png".into(),
                        image_width: 1440,
                        image_height: 900,
                        region: VisualRegion {
                            x_bp: 2400,
                            y_bp: 4100,
                            width_bp: 0,
                            height_bp: 0,
                            crop_path: Some("/tmp/crops/ann-2.png".into()),
                            context_path: None,
                        },
                    },
                    body: "Match this frosted border radius".into(),
                    status: AnnotationStatus::Open,
                    created_at_secs: 2,
                    updated_at_secs: 2,
                },
                AnnotationItem {
                    id: "ann-pr-3".into(),
                    number: 3,
                    space_id: "pr-review".into(),
                    anchor: AnnotationAnchor::DiffLine {
                        repo_root: "/work/pulse-api".into(),
                        file_path: "src/router.rs".into(),
                        side: AnnotationDiffSide::Right,
                        start_line: 42,
                        end_line: 42,
                        hunk_header: "@@ -38,6 +38,9 @@".into(),
                        code_excerpt: "let delay = policy.base_backoff_ms << shift;".into(),
                    },
                    body: "Cap exponential backoff at policy.max_backoff_ms".into(),
                    status: AnnotationStatus::Open,
                    created_at_secs: 3,
                    updated_at_secs: 3,
                },
            ],
            last_prompt: String::new(),
            dirty: true,
        }
    }
}

#[vmux_api::ui_state(Default, Eq)]
struct AnnotationDemoUiState {
    open_count: u32,
    items: Vec<AnnotationItem>,
    last_prompt: String,
}

#[vmux_api::ui_event(Default, Eq)]
struct AddDemoAnnotation {
    kind: String,
    target: String,
    body: String,
}

#[vmux_api::ui_event(Default, Eq)]
struct ToggleDemoAnnotation {
    id: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
struct DispatchDemoAnnotations;

fn on_add(trigger: On<UiEvent<AddDemoAnnotation>>, mut store: ResMut<AnnotationDemoStore>) {
    let body = trigger.body.trim().to_string();
    if body.is_empty() {
        return;
    }
    let number = store.next_number;
    store.next_number = store.next_number.saturating_add(1);
    let target = trigger.target.trim();
    let anchor = match trigger.kind.as_str() {
        "diff" => AnnotationAnchor::DiffLine {
            repo_root: "/work/pulse-api".into(),
            file_path: if target.is_empty() {
                "src/cache.rs".into()
            } else {
                target.into()
            },
            side: AnnotationDiffSide::Right,
            start_line: 18,
            end_line: 18,
            hunk_header: "@@ -15,4 +15,7 @@".into(),
            code_excerpt: String::new(),
        },
        _ => AnnotationAnchor::VisualRegion {
            url: if target.is_empty() {
                "http://127.0.0.1:4173/".into()
            } else {
                target.into()
            },
            title: "Preview".into(),
            page_kind: "browser".into(),
            region: VisualRegion {
                x_bp: 3200,
                y_bp: 4800,
                width_bp: 0,
                height_bp: 0,
                crop_path: None,
                context_path: None,
            },
        },
    };
    store.items.push(AnnotationItem {
        id: format!("ann-pr-{number}"),
        number,
        space_id: "pr-review".into(),
        anchor,
        body,
        status: AnnotationStatus::Open,
        created_at_secs: u64::from(number),
        updated_at_secs: u64::from(number),
    });
    store.dirty = true;
}

fn on_toggle(trigger: On<UiEvent<ToggleDemoAnnotation>>, mut store: ResMut<AnnotationDemoStore>) {
    for item in &mut store.items {
        if item.id == trigger.id {
            item.status = if item.status == AnnotationStatus::Resolved {
                AnnotationStatus::Open
            } else {
                AnnotationStatus::Resolved
            };
            store.dirty = true;
            break;
        }
    }
}

fn on_dispatch(
    _trigger: On<UiEvent<DispatchDemoAnnotations>>,
    mut store: ResMut<AnnotationDemoStore>,
) {
    let mut lines = vec![String::from("Address the following user annotations:")];
    let mut count = 0usize;
    for item in &mut store.items {
        if item.status == AnnotationStatus::Open {
            item.status = AnnotationStatus::Dispatched;
            lines.push(format!("{}. {}", item.number, item.body));
            count += 1;
        }
    }
    if count > 0 {
        store.last_prompt = lines.join("\n");
        store.dirty = true;
    }
}

fn publish(
    store: Res<AnnotationDemoStore>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<AnnotationDemoUiState>,
) {
    let open_count = store
        .items
        .iter()
        .filter(|i| i.status == AnnotationStatus::Open)
        .count() as u32;
    writer.sync_all(
        pages,
        &AnnotationDemoUiState {
            open_count,
            items: store.items.clone(),
            last_prompt: store.last_prompt.clone(),
        },
    );
}

#[component]
fn AnnotationPageView() -> Element {
    let binding = use_ui_state::<AnnotationDemoUiState>();
    let state = binding.state.read().clone();
    let mut body = use_signal(String::new);
    let mut kind = use_signal(|| "visual".to_string());
    let mut target = use_signal(|| "http://127.0.0.1:4173/".to_string());

    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            div { class: "flex items-center justify-between",
                div {
                    h1 { class: "text-xl font-semibold tracking-tight", "Vmux Annotations (vmux_annotation)" }
                    p { class: "text-sm text-zinc-400", "Universal cross-page visual, DOM, image, and Git diff annotations." }
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-xs font-medium text-white cursor-pointer disabled:opacity-40",
                    disabled: state.open_count == 0,
                    onclick: move |_| {
                        let _ = send_ui_event(&DispatchDemoAnnotations);
                    },
                    "Send {state.open_count} to Session"
                }
            }
            div { class: "flex gap-2",
                button {
                    class: if kind() == "visual" { "rounded-lg bg-zinc-800 px-3 py-1.5 text-xs font-medium text-white" } else { "rounded-lg border border-zinc-800 px-3 py-1.5 text-xs text-zinc-400" },
                    onclick: move |_| {
                        kind.set("visual".to_string());
                        target.set("http://127.0.0.1:4173/".to_string());
                    },
                    "Page Pin"
                }
                button {
                    class: if kind() == "diff" { "rounded-lg bg-zinc-800 px-3 py-1.5 text-xs font-medium text-white" } else { "rounded-lg border border-zinc-800 px-3 py-1.5 text-xs text-zinc-400" },
                    onclick: move |_| {
                        kind.set("diff".to_string());
                        target.set("src/router.rs".to_string());
                    },
                    "Diff Line"
                }
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 placeholder:text-zinc-500",
                    value: "{body}",
                    placeholder: "Describe feedback...",
                    oninput: move |event| body.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-emerald-600 hover:bg-emerald-500 px-4 py-1.5 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AddDemoAnnotation {
                            kind: kind(),
                            target: target(),
                            body: body(),
                        });
                        body.set(String::new());
                    },
                    "Add"
                }
            }
            ul { class: "space-y-2",
                for item in state.items {
                    AnnotationDemoRow { key: "{item.id}", item }
                }
            }
            if !state.last_prompt.is_empty() {
                pre { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-emerald-300 whitespace-pre-wrap",
                    "{state.last_prompt}"
                }
            }
        }
    }
}

#[component]
fn AnnotationDemoRow(item: AnnotationItem) -> Element {
    let resolved = item.status == AnnotationStatus::Resolved;
    let id = item.id.clone();
    let tag = match &item.anchor {
        AnnotationAnchor::BrowserElement { css_selector, .. } => format!("DOM · {css_selector}"),
        AnnotationAnchor::ImageRegion { file_path, .. } => format!("Image · {file_path}"),
        AnnotationAnchor::DiffLine {
            file_path,
            start_line,
            ..
        } => format!("Diff · {file_path}:{start_line}"),
        AnnotationAnchor::CodeRange {
            file_path,
            start_line,
            ..
        } => format!("Code · {file_path}:{start_line}"),
        AnnotationAnchor::VisualRegion { url, .. } => format!("Page · {url}"),
    };
    rsx! {
        li { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2.5",
            div { class: "space-y-0.5",
                div { class: "flex items-center gap-2 text-xs text-zinc-400 font-mono",
                    span { class: "rounded-full bg-zinc-800 px-1.5 py-0.5 text-zinc-200", "#{item.number}" }
                    span { "{tag}" }
                    span { class: "uppercase text-[10px]", "{item.status:?}" }
                }
                p { class: if resolved { "text-sm line-through text-zinc-500" } else { "text-sm text-zinc-100" }, "{item.body}" }
            }
            button {
                class: "rounded-md border border-zinc-700 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-800 cursor-pointer",
                onclick: move |_| {
                    let _ = send_ui_event(&ToggleDemoAnnotation { id: id.clone() });
                },
                if resolved { "Reopen" } else { "Resolve" }
            }
        }
    }
}
