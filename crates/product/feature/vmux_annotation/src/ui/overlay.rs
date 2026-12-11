#![allow(non_snake_case)]

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDraft, AnnotationDraftBodyRequest, AnnotationDraftCancelRequest,
    AnnotationDraftCommitRequest, AnnotationDragEndRequest, AnnotationDragStartRequest,
    AnnotationItem, AnnotationModeToggleRequest, AnnotationStatus, AnnotationTool,
    AnnotationUiState, VisualRegion,
};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub fn AnnotationOverlay(
    active_url: String,
    active_title: String,
    page_kind: String,
    left_px: f32,
    top_px: f32,
    right_px: f32,
    bottom_px: f32,
    on_overlay_active: EventHandler<bool>,
) -> Element {
    let ui = use_ui_state::<AnnotationUiState>().state;
    let state = ui.read().clone();
    let mode_active = state.mode_active;
    let canvas_size = use_hook(|| Rc::new(Cell::new((1000.0_f64, 700.0_f64))));

    use_effect(use_reactive!(|(mode_active)| {
        on_overlay_active.call(mode_active);
    }));

    if !mode_active {
        return rsx! {};
    }

    let overlay_style =
        format!("left:{left_px}px;top:{top_px}px;right:{right_px}px;bottom:{bottom_px}px;");
    let visible_items: Vec<AnnotationItem> = state
        .items
        .into_iter()
        .filter(|item| item.status != AnnotationStatus::Resolved)
        .filter(|item| AnchorMatchesUrl(&item.anchor).matches(&active_url))
        .collect();
    let size_resize = Rc::clone(&canvas_size);
    let size_down = Rc::clone(&canvas_size);
    let size_up = Rc::clone(&canvas_size);
    let up_url = active_url.clone();
    let up_title = active_title.clone();
    let up_kind = page_kind.clone();
    let current_tool = state.tool;
    let has_draft = state.draft.is_some();

    rsx! {
        div {
            id: "vmux-annotation-overlay",
            tabindex: 0,
            class: "pointer-events-auto fixed z-40 cursor-crosshair select-none overflow-hidden rounded-b-[var(--radius)] bg-primary/[0.03] ring-1 ring-inset ring-primary/35 outline-none",
            style: "{overlay_style}",
            onresize: move |event: ResizeEvent| {
                if let Ok(box_size) = event.get_content_box_size()
                    && box_size.width > 1.0
                    && box_size.height > 1.0
                {
                    size_resize.set((box_size.width, box_size.height));
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    event.prevent_default();
                    event.stop_propagation();
                    if has_draft {
                        let _ = send(&AnnotationDraftCancelRequest);
                    } else {
                        let _ = send(&AnnotationModeToggleRequest {
                            active: Some(false),
                            tool: None,
                        });
                    }
                }
            },
            onmousedown: move |event: MouseEvent| {
                if has_draft {
                    return;
                }
                let coords = event.element_coordinates();
                let (x_bp, y_bp) = CanvasPoint(size_down.get()).to_bp(coords.x, coords.y);
                let _ = send(&AnnotationDragStartRequest { x_bp, y_bp });
            },
            onmouseup: move |event: MouseEvent| {
                if has_draft {
                    return;
                }
                let coords = event.element_coordinates();
                let (x_bp, y_bp) = CanvasPoint(size_up.get()).to_bp(coords.x, coords.y);
                let _ = send(&AnnotationDragEndRequest {
                    x_bp,
                    y_bp,
                    url: up_url.clone(),
                    title: up_title.clone(),
                    page_kind: up_kind.clone(),
                });
            },
            AnnotationToolbar { tool: current_tool }
            for item in visible_items {
                AnnotationMarker { key: "{item.id}", item }
            }
            if let Some(draft) = state.draft {
                InlineAnnotationPopover { draft }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CanvasPoint((f64, f64));

impl CanvasPoint {
    fn to_bp(self, x: f64, y: f64) -> (u16, u16) {
        let (w, h) = self.0;
        let x_bp = ((x / w.max(1.0)).clamp(0.0, 1.0) * 10_000.0).round() as u16;
        let y_bp = ((y / h.max(1.0)).clamp(0.0, 1.0) * 10_000.0).round() as u16;
        (x_bp, y_bp)
    }
}

struct AnchorMatchesUrl<'a>(&'a AnnotationAnchor);

impl<'a> AnchorMatchesUrl<'a> {
    fn matches(self, active_url: &str) -> bool {
        match self.0 {
            AnnotationAnchor::VisualRegion { url, .. }
            | AnnotationAnchor::BrowserElement { url, .. } => {
                url.is_empty() || active_url.is_empty() || url == active_url
            }
            AnnotationAnchor::ImageRegion { file_path, .. } => {
                active_url.ends_with(file_path) || active_url == file_path
            }
            AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => false,
        }
    }

    fn region(self) -> Option<&'a VisualRegion> {
        match self.0 {
            AnnotationAnchor::VisualRegion { region, .. }
            | AnnotationAnchor::ImageRegion { region, .. }
            | AnnotationAnchor::BrowserElement { region, .. } => Some(region),
            AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => None,
        }
    }
}

#[component]
fn AnnotationToolbar(tool: AnnotationTool) -> Element {
    rsx! {
        div {
            class: "pointer-events-auto absolute left-1/2 top-3 z-20 flex -translate-x-1/2 items-center gap-1.5 rounded-full border border-border/70 bg-popover/95 px-2.5 py-1 shadow-lg backdrop-blur-md",
            onmousedown: move |event: MouseEvent| event.stop_propagation(),
            onmouseup: move |event: MouseEvent| event.stop_propagation(),
            LineIconView { icon: LineIcon::Pencil, class: "size-3 text-primary".to_string() }
            span { class: "text-[11px] font-medium text-foreground",
                "{translate(\"annotate-overlay-hint\")}"
            }
            div { class: "mx-1 h-3.5 w-px bg-border/70" }
            for (kind, label_key) in [
                (AnnotationTool::Auto, "annotate-tool-auto"),
                (AnnotationTool::Pin, "annotate-tool-pin"),
                (AnnotationTool::Box, "annotate-tool-box"),
            ] {
                button {
                    key: "{label_key}",
                    r#type: "button",
                    class: if tool == kind {
                        "cursor-pointer rounded-full bg-foreground/[0.12] px-2 py-0.5 text-[10px] font-medium text-foreground"
                    } else {
                        "cursor-pointer rounded-full px-2 py-0.5 text-[10px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                    },
                    onclick: move |_| {
                        let _ = send(&AnnotationModeToggleRequest {
                            active: Some(true),
                            tool: Some(kind),
                        });
                    },
                    "{translate(label_key)}"
                }
            }
            button {
                r#type: "button",
                class: "ml-1 cursor-pointer rounded-full bg-foreground/[0.08] px-2.5 py-0.5 text-[10px] font-medium text-foreground transition-colors hover:bg-foreground/[0.14]",
                onclick: move |_| {
                    let _ = send(&AnnotationModeToggleRequest {
                        active: Some(false),
                        tool: None,
                    });
                },
                "{translate(\"annotate-stop\")}"
            }
        }
    }
}

#[component]
fn AnnotationMarker(item: AnnotationItem) -> Element {
    let Some(region) = AnchorMatchesUrl(&item.anchor).region() else {
        return rsx! {};
    };
    let left_pct = f32::from(region.x_bp) / 100.0;
    let top_pct = f32::from(region.y_bp) / 100.0;
    if region.width_bp > 0 && region.height_bp > 0 {
        let width_pct = f32::from(region.width_bp) / 100.0;
        let height_pct = f32::from(region.height_bp) / 100.0;
        let box_style = format!(
            "left:{left_pct:.2}%;top:{top_pct:.2}%;width:{width_pct:.2}%;height:{height_pct:.2}%;"
        );
        rsx! {
            div {
                class: "pointer-events-none absolute rounded-md border-2 border-primary bg-primary/10",
                style: "{box_style}",
                span { class: "absolute -left-2 -top-2 flex h-5 min-w-5 items-center justify-center rounded-full bg-primary px-1 font-mono text-[10px] font-semibold text-primary-foreground shadow",
                    "{item.number}"
                }
            }
        }
    } else {
        let pin_style = format!("left:{left_pct:.2}%;top:{top_pct:.2}%;");
        rsx! {
            div {
                class: "pointer-events-none absolute -translate-x-1/2 -translate-y-1/2 flex h-6 min-w-6 items-center justify-center rounded-full border-2 border-background bg-primary px-1 font-mono text-[10px] font-semibold text-primary-foreground shadow-md",
                style: "{pin_style}",
                "{item.number}"
            }
        }
    }
}

#[component]
fn InlineAnnotationPopover(draft: AnnotationDraft) -> Element {
    let region = AnchorMatchesUrl(&draft.anchor)
        .region()
        .cloned()
        .unwrap_or_default();
    let raw_x = f32::from(region.x_bp.saturating_add(region.width_bp)) / 100.0;
    let raw_y = f32::from(region.y_bp) / 100.0;
    let popover_left = raw_x.clamp(8.0, 68.0);
    let popover_top = raw_y.clamp(10.0, 66.0);
    let popover_style = format!("left:{popover_left:.2}%;top:{popover_top:.2}%;");
    let can_save = !draft.body.trim().is_empty();

    rsx! {
        if region.width_bp > 0 && region.height_bp > 0 {
            div {
                class: "pointer-events-none absolute rounded-md border-2 border-dashed border-primary bg-primary/10",
                style: format!(
                    "left:{:.2}%;top:{:.2}%;width:{:.2}%;height:{:.2}%;",
                    f32::from(region.x_bp) / 100.0,
                    f32::from(region.y_bp) / 100.0,
                    f32::from(region.width_bp) / 100.0,
                    f32::from(region.height_bp) / 100.0,
                ),
            }
        } else {
            div {
                class: "pointer-events-none absolute -translate-x-1/2 -translate-y-1/2 h-4 w-4 rounded-full border-2 border-background bg-primary shadow",
                style: format!(
                    "left:{:.2}%;top:{:.2}%;",
                    f32::from(region.x_bp) / 100.0,
                    f32::from(region.y_bp) / 100.0,
                ),
            }
        }
        div {
            class: "pointer-events-auto absolute z-30 w-72 cursor-default rounded-xl border border-border/80 bg-popover p-2.5 shadow-2xl",
            style: "{popover_style}",
            onmousedown: move |event: MouseEvent| event.stop_propagation(),
            onmouseup: move |event: MouseEvent| event.stop_propagation(),
            textarea {
                autofocus: true,
                rows: 3,
                value: "{draft.body}",
                placeholder: translate("annotate-popover-placeholder"),
                class: "w-full resize-none rounded-lg border border-border/70 bg-background p-2 text-xs text-foreground outline-none placeholder:text-muted-foreground/70 focus:border-foreground/30",
                oninput: move |event: FormEvent| {
                    let _ = send(&AnnotationDraftBodyRequest {
                        body: event.value(),
                    });
                },
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Enter && (event.modifiers().meta() || event.modifiers().ctrl()) && can_save {
                        event.prevent_default();
                        event.stop_propagation();
                        let _ = send(&AnnotationDraftCommitRequest);
                    } else if event.key() == Key::Escape {
                        event.prevent_default();
                        event.stop_propagation();
                        let _ = send(&AnnotationDraftCancelRequest);
                    }
                },
            }
            div { class: "mt-2 flex items-center justify-end gap-1.5",
                button {
                    r#type: "button",
                    class: "inline-flex h-6 cursor-pointer items-center rounded-md px-2 text-[11px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCancelRequest);
                    },
                    "{translate(\"common-cancel\")}"
                }
                button {
                    r#type: "button",
                    disabled: !can_save,
                    class: "vmux-primary-action inline-flex h-6 cursor-pointer items-center rounded-md px-2.5 text-[11px] font-medium disabled:cursor-default disabled:opacity-45",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCommitRequest);
                    },
                    "{translate(\"common-save\")}"
                }
            }
        }
    }
}
