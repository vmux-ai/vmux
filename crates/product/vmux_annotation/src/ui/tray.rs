use std::cell::Cell;

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationClearResolvedRequest, AnnotationCreateRequest,
    AnnotationDeleteRequest, AnnotationDiffSide, AnnotationDispatchSessionRequest, AnnotationDraft,
    AnnotationDraftBodyRequest, AnnotationDraftCancelRequest, AnnotationDraftCommitRequest,
    AnnotationItem, AnnotationJumpRequest, AnnotationModeToggleRequest,
    AnnotationQuickNoteBodyRequest, AnnotationStatus, AnnotationStatusRequest, AnnotationTool,
    AnnotationTrayToggleRequest, AnnotationUiState, VisualRegion,
};
use vmux_ui::components::collection_toolbar::{CollectionToolbar, FilterChip};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownPopup};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

#[component]
pub fn AnnotationTray(
    active_url: String,
    active_title: String,
    page_kind: String,
    #[props(default)] dismiss_revision: u64,
    on_overlay_active: EventHandler<bool>,
) -> Element {
    let ui = use_ui_state::<AnnotationUiState>().state;
    let ime = use_ime_guard();
    let state = ui.read().clone();
    let tray_open = state.tray_open;
    let mode_active = state.mode_active;
    let open_count = state.open_count;
    let total_count = state.items.len();
    let tool_chips = vec![
        FilterChip {
            id: "auto".into(),
            label: translate("annotate-tool-auto"),
            active: state.tool == AnnotationTool::Auto,
            count: None,
        },
        FilterChip {
            id: "pin".into(),
            label: translate("annotate-tool-pin"),
            active: state.tool == AnnotationTool::Pin,
            count: None,
        },
        FilterChip {
            id: "box".into(),
            label: translate("annotate-tool-box"),
            active: state.tool == AnnotationTool::Box,
            count: None,
        },
    ];
    let has_resolved = state
        .items
        .iter()
        .any(|item| item.status == AnnotationStatus::Resolved);
    let quick_body = state.quick_note_draft.clone();
    let can_add_note = !quick_body.trim().is_empty();

    let last_dismiss = use_hook(|| Cell::new(dismiss_revision));
    use_effect(use_reactive!(|(dismiss_revision)| {
        if dismiss_revision != last_dismiss.replace(dismiss_revision) && ui.peek().tray_open {
            let _ = send(&AnnotationTrayToggleRequest { open: Some(false) });
        }
    }));

    use_effect(use_reactive!(|(tray_open)| {
        on_overlay_active.call(tray_open);
    }));
    use_drop(move || {
        on_overlay_active.call(false);
    });

    let trigger_class = if mode_active {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-primary/15 text-foreground ring-1 ring-inset ring-primary/40 transition-colors hover:bg-primary/20"
    } else if tray_open {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.09] text-foreground transition-colors"
    } else if open_count > 0 {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-foreground transition-colors hover:bg-glass-hover"
    } else {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground"
    };

    let note_url = active_url.clone();
    let note_title = active_title.clone();
    let note_kind = page_kind.clone();
    let note_submit_body = quick_body.clone();

    rsx! {
        Dropdown {
            open: tray_open,
            class: "relative shrink-0".to_string(),
            on_dismiss: move |_| {
                let _ = send(&AnnotationTrayToggleRequest { open: Some(false) });
            },
            button {
                r#type: "button",
                "data-vmux-dropdown-trigger": "true",
                aria_label: translate("annotate-title"),
                aria_pressed: mode_active,
                title: format!("{} (\u{2318}\u{21E7}A)", translate("annotate-title")),
                class: "{trigger_class}",
                onclick: move |_| {
                    let _ = send(&AnnotationModeToggleRequest {
                        active: Some(!mode_active),
                        tool: Some(AnnotationTool::Auto),
                    });
                },
                LineIconView { icon: LineIcon::SquareMousePointer, class: "size-3.5 shrink-0".to_string() }
                if open_count > 0 {
                    span { class: "pointer-events-none absolute -right-0.5 -top-0.5 flex h-3.5 min-w-3.5 items-center justify-center rounded-full bg-foreground px-1 font-mono text-[9px] font-semibold leading-none text-background",
                        "{open_count}"
                    }
                }
            }
            if tray_open {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-96 max-w-[calc(100vw-1rem)] overflow-hidden rounded-xl border border-border/70 bg-popover p-0 shadow-xl",
                    CollectionToolbar {
                        toolbar_label: translate("annotate-title"),
                        visible_count: Some(open_count as usize),
                        total_count: Some(total_count),
                        filters: tool_chips,
                        on_toggle_filter: EventHandler::new(move |id: String| {
                            let tool = match id.as_str() {
                                "pin" => AnnotationTool::Pin,
                                "box" => AnnotationTool::Box,
                                _ => AnnotationTool::Auto,
                            };
                            let _ = send(&AnnotationModeToggleRequest {
                                active: Some(true),
                                tool: Some(tool),
                            });
                        }),
                        class: "border-border/60 bg-transparent px-3 py-2.5".to_string(),
                        trailing: Some(rsx! {
                            div { class: "flex min-w-0 items-center gap-2",
                                LineIconView { icon: LineIcon::SquareMousePointer, class: "size-3.5 shrink-0 text-muted-foreground".to_string() }
                                span { class: "truncate text-xs font-semibold text-foreground",
                                    "{translate(\"annotate-title\")}"
                                }
                            }
                            button {
                                r#type: "button",
                                class: if mode_active {
                                    "inline-flex h-6 cursor-pointer items-center gap-1 rounded-md border border-primary/40 bg-primary/15 px-2 text-[10px] font-medium text-foreground"
                                } else {
                                    "inline-flex h-6 cursor-pointer items-center gap-1 rounded-md border border-border/70 bg-card px-2 text-[10px] font-medium text-foreground transition-colors hover:bg-foreground/[0.06]"
                                },
                                onclick: move |_| {
                                    let _ = send(&AnnotationModeToggleRequest {
                                        active: Some(!mode_active),
                                        tool: None,
                                    });
                                },
                                LineIconView { icon: LineIcon::Plus, class: "size-2.5".to_string() }
                                if mode_active {
                                    "{translate(\"annotate-stop\")}"
                                } else {
                                    "{translate(\"annotate-pick-page\")}"
                                }
                            }
                        }),
                    }
                    if let Some(draft) = state.draft.clone() {
                        TrayDraftComposer { draft }
                    }
                    div { class: "border-b border-border/50 p-2.5",
                        div { class: "flex items-center gap-1.5",
                            input {
                                r#type: "text",
                                value: "{quick_body}",
                                placeholder: translate("annotate-quick-placeholder"),
                                class: "h-7 min-w-0 flex-1 rounded-md border border-border/70 bg-background px-2 text-xs text-foreground outline-none placeholder:text-muted-foreground/70 focus:border-foreground/30",
                                oncompositionstart: move |_| {
                                    let _ = ImeComposition::from((ime, true));
                                },
                                oncompositionend: move |_| {
                                    let _ = ImeComposition::from((ime, false));
                                },
                                oninput: move |event: FormEvent| {
                                    let _ = send(&AnnotationQuickNoteBodyRequest {
                                        body: event.value(),
                                    });
                                },
                                onkeydown: move |event: KeyboardEvent| {
                                    if ImeKeyHandled::from((ime, &event)).0 {
                                        return;
                                    }
                                    if event.key() == Key::Enter && can_add_note {
                                        event.prevent_default();
                                        let _ = send(&AnnotationCreateRequest {
                                            anchor: AnnotationAnchor::VisualRegion {
                                                url: note_url.clone(),
                                                title: note_title.clone(),
                                                page_kind: note_kind.clone(),
                                                region: VisualRegion::default(),
                                            },
                                            body: note_submit_body.clone(),
                                        });
                                    }
                                },
                            }
                            button {
                                r#type: "button",
                                disabled: !can_add_note,
                                class: "inline-flex h-7 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-card px-2.5 text-[11px] font-medium text-foreground transition-colors hover:bg-foreground/[0.06] disabled:cursor-default disabled:opacity-45",
                                onclick: move |_| {
                                    let _ = send(&AnnotationCreateRequest {
                                        anchor: AnnotationAnchor::VisualRegion {
                                            url: active_url.clone(),
                                            title: active_title.clone(),
                                            page_kind: page_kind.clone(),
                                            region: VisualRegion::default(),
                                        },
                                        body: quick_body.clone(),
                                    });
                                },
                                "{translate(\"common-add\")}"
                            }
                        }
                    }
                    div { class: "flex max-h-80 flex-col gap-1.5 overflow-y-auto p-2",
                        if state.items.is_empty() {
                            div { class: "px-3 py-6 text-center",
                                p { class: "text-xs font-medium text-foreground/85",
                                    "{translate(\"annotate-empty\")}"
                                }
                                p { class: "mt-1 text-[11px] leading-relaxed text-muted-foreground",
                                    "{translate(\"annotate-empty-detail\")}"
                                }
                            }
                        } else {
                            for item in state.items {
                                AnnotationRow { key: "{item.id}", item }
                            }
                        }
                    }
                    if open_count > 0 || has_resolved {
                        div { class: "flex items-center justify-between gap-2 border-t border-border/60 p-2",
                            if has_resolved {
                                button {
                                    r#type: "button",
                                    class: "inline-flex h-7 cursor-pointer items-center rounded-md px-2 text-[11px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                                    onclick: move |_| {
                                        let _ = send(&AnnotationClearResolvedRequest);
                                    },
                                    "{translate(\"annotate-clear-resolved\")}"
                                }
                            } else {
                                span {}
                            }
                            if open_count > 0 {
                                button {
                                    r#type: "button",
                                    class: "vmux-primary-action inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-md px-3 text-[11px] font-medium",
                                    onclick: move |_| {
                                        let _ = send(&AnnotationDispatchSessionRequest {
                                            ids: Vec::new(),
                                            extra_instruction: None,
                                        });
                                    },
                                    LineIconView { icon: LineIcon::Play, class: "size-2.5".to_string() }
                                    "{translate_with(\"annotate-send-session\", &[(\"count\", TranslationValue::Number(i64::from(open_count)))])}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

struct AnchorSummary<'a>(&'a AnnotationAnchor);

impl From<AnchorSummary<'_>> for String {
    fn from(summary: AnchorSummary<'_>) -> Self {
        match summary.0 {
            AnnotationAnchor::VisualRegion {
                url,
                page_kind,
                region,
                ..
            } => {
                let target = if url.is_empty() {
                    page_kind.as_str()
                } else {
                    url.as_str()
                };
                if region.x_bp == 0 && region.y_bp == 0 && region.width_bp == 0 {
                    target.to_string()
                } else {
                    format!(
                        "{target} · {:.0}%,{:.0}%",
                        f32::from(region.x_bp) / 100.0,
                        f32::from(region.y_bp) / 100.0
                    )
                }
            }
            AnnotationAnchor::ImageRegion { file_path, .. } => file_path.clone(),
            AnnotationAnchor::BrowserElement { css_selector, .. } => css_selector.clone(),
            AnnotationAnchor::DiffLine {
                file_path,
                side,
                start_line,
                ..
            } => {
                let side_tag = match side {
                    AnnotationDiffSide::Left => "L",
                    AnnotationDiffSide::Right => "R",
                };
                format!("{file_path}:{start_line} ({side_tag})")
            }
            AnnotationAnchor::CodeRange {
                file_path,
                start_line,
                end_line,
                ..
            } => {
                if start_line == end_line {
                    format!("{file_path}:{start_line}")
                } else {
                    format!("{file_path}:{start_line}-{end_line}")
                }
            }
        }
    }
}

#[component]
fn TrayDraftComposer(draft: AnnotationDraft) -> Element {
    let ime = use_ime_guard();
    let anchor_label = String::from(AnchorSummary(&draft.anchor));
    let excerpt = match &draft.anchor {
        AnnotationAnchor::DiffLine { code_excerpt, .. }
        | AnnotationAnchor::CodeRange { code_excerpt, .. } => code_excerpt.clone(),
        AnnotationAnchor::BrowserElement { text_excerpt, .. } => text_excerpt.clone(),
        AnnotationAnchor::VisualRegion { .. } | AnnotationAnchor::ImageRegion { .. } => {
            String::new()
        }
    };
    let can_save = !draft.body.trim().is_empty();
    rsx! {
        div { class: "border-b border-border/60 bg-primary/[0.05] p-2.5",
            div { class: "mb-1.5 flex items-center justify-between gap-2",
                span { class: "truncate font-mono text-[10px] font-medium text-foreground/85",
                    "{anchor_label}"
                }
                button {
                    r#type: "button",
                    class: "cursor-pointer rounded px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCancelRequest);
                    },
                    "{translate(\"common-cancel\")}"
                }
            }
            if !excerpt.is_empty() {
                pre { class: "mb-1.5 truncate rounded bg-foreground/[0.05] px-2 py-1 font-mono text-[10px] text-muted-foreground",
                    "{excerpt}"
                }
            }
            div { class: "flex items-center gap-1.5",
                input {
                    r#type: "text",
                    autofocus: true,
                    value: "{draft.body}",
                    placeholder: translate("annotate-popover-placeholder"),
                    class: "h-7 min-w-0 flex-1 rounded-md border border-border/70 bg-background px-2 text-xs text-foreground outline-none placeholder:text-muted-foreground/70 focus:border-foreground/30",
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ime, true));
                    },
                    oncompositionend: move |_| {
                        let _ = ImeComposition::from((ime, false));
                    },
                    oninput: move |event: FormEvent| {
                        let _ = send(&AnnotationDraftBodyRequest {
                            body: event.value(),
                        });
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if ImeKeyHandled::from((ime, &event)).0 {
                            return;
                        }
                        if event.key() == Key::Enter && can_save {
                            event.prevent_default();
                            let _ = send(&AnnotationDraftCommitRequest);
                        } else if event.key() == Key::Escape {
                            event.prevent_default();
                            event.stop_propagation();
                            let _ = send(&AnnotationDraftCancelRequest);
                        }
                    },
                }
                button {
                    r#type: "button",
                    disabled: !can_save,
                    class: "vmux-primary-action inline-flex h-7 shrink-0 cursor-pointer items-center justify-center rounded-md px-2.5 text-[11px] font-medium disabled:cursor-default disabled:opacity-45",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCommitRequest);
                    },
                    "{translate(\"common-add\")}"
                }
            }
        }
    }
}

#[component]
fn AnnotationRow(item: AnnotationItem) -> Element {
    let resolved = item.status == AnnotationStatus::Resolved;
    let dispatched = item.status == AnnotationStatus::Dispatched;
    let stale = item.status == AnnotationStatus::Stale;
    let (has_crop, has_context) = match &item.anchor {
        AnnotationAnchor::VisualRegion { region, .. }
        | AnnotationAnchor::ImageRegion { region, .. }
        | AnnotationAnchor::BrowserElement { region, .. } => {
            (region.crop_path.is_some(), region.context_path.is_some())
        }
        AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => (false, false),
    };
    let jump_id = item.id.clone();
    let toggle_id = item.id.clone();
    let delete_id = item.id.clone();
    let anchor_text = String::from(AnchorSummary(&item.anchor));

    rsx! {
        div { class: "rounded-lg border border-border/60 bg-card/55 p-2 text-xs",
            div { class: "flex items-start justify-between gap-2",
                button {
                    r#type: "button",
                    title: "{anchor_text}",
                    class: "flex min-w-0 cursor-pointer items-center gap-1.5 text-left transition-colors hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&AnnotationJumpRequest {
                            id: jump_id.clone(),
                        });
                    },
                    span { class: "inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full bg-foreground/[0.1] px-1 font-mono text-[10px] font-semibold text-foreground",
                        "{item.number}"
                    }
                    span { class: "truncate font-mono text-[10px] text-muted-foreground hover:underline",
                        "{anchor_text}"
                    }
                }
                div { class: "flex shrink-0 items-center gap-0.5",
                    button {
                        r#type: "button",
                        aria_label: translate("annotate-resolve"),
                        title: translate("annotate-resolve"),
                        class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground",
                        onclick: move |_| {
                            let next = if resolved {
                                AnnotationStatus::Open
                            } else {
                                AnnotationStatus::Resolved
                            };
                            let _ = send(&AnnotationStatusRequest {
                                id: toggle_id.clone(),
                                status: next,
                            });
                        },
                        LineIconView { icon: LineIcon::Check, class: "size-3".to_string() }
                    }
                    button {
                        r#type: "button",
                        aria_label: translate("common-delete"),
                        title: translate("common-delete"),
                        class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive",
                        onclick: move |_| {
                            let _ = send(&AnnotationDeleteRequest {
                                id: delete_id.clone(),
                            });
                        },
                        LineIconView { icon: LineIcon::Trash, class: "size-3".to_string() }
                    }
                }
            }
            p {
                class: if resolved {
                    "mt-1 line-through text-xs text-muted-foreground"
                } else {
                    "mt-1 whitespace-pre-wrap text-xs text-foreground"
                },
                "{item.body}"
            }
            if dispatched || stale || has_crop || has_context {
                div { class: "mt-1 flex flex-wrap items-center gap-1",
                    if has_crop || has_context {
                        span { class: "inline-flex items-center gap-1 rounded bg-foreground/[0.07] px-1.5 py-px font-mono text-[9px] text-muted-foreground",
                            LineIconView { icon: LineIcon::Image, class: "size-2.5".to_string() }
                            if has_crop && has_context { "PNG ×2" } else { "PNG" }
                        }
                    }
                    if dispatched {
                        span { class: "inline-block rounded bg-foreground/[0.07] px-1.5 py-px font-mono text-[9px] text-muted-foreground",
                            "{translate(\"annotate-status-dispatched\")}"
                        }
                    }
                    if stale {
                        span { class: "inline-block rounded bg-warning/15 px-1.5 py-px font-mono text-[9px] font-medium text-warning",
                            "{translate(\"annotate-status-stale\")}"
                        }
                    }
                }
            }
        }
    }
}
