use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{AgentPromptKind, InspectorView, SnapshotDiff, SnapshotSummary};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::Input;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::{
    InspectorAgentActionRequest, InspectorSelectViewRequest, InspectorSnapshotCaptureRequest,
    InspectorSnapshotDeleteRequest, InspectorSnapshotDiffRequest, InspectorSnapshotPinRequest,
    InspectorTraceFilterRequest, InspectorUiState,
};

#[component]
pub(super) fn SnapshotsView(state: InspectorUiState) -> Element {
    let mut label = use_signal(String::new);
    let before_id = state
        .compare_before
        .clone()
        .or_else(|| state.snapshots.last().map(|snap| snap.id.clone()))
        .unwrap_or_default();
    let after_id = state.compare_after.clone();
    let can_compare = !before_id.is_empty();
    let before_for_live = before_id.clone();
    let before_for_pair = before_id.clone();
    let after_for_pair = after_id.clone();

    rsx! {
        div { class: "space-y-4",
            div { class: "flex flex-wrap items-center gap-2 rounded-xl bg-foreground/[0.025] p-3",
                div { class: "min-w-48 flex-1",
                    Input {
                        value: label(),
                        placeholder: translate("inspector-snapshot-label-placeholder"),
                        oninput: move |event: FormEvent| label.set(event.value()),
                    }
                }
                Button {
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorSnapshotCaptureRequest { label: label() });
                        label.set(String::new());
                    },
                    {translate("inspector-capture-snapshot")}
                }
                if can_compare {
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorSnapshotDiffRequest {
                                before_id: before_for_live.clone(),
                                after_id: None,
                                live: true,
                            });
                        },
                        {translate("inspector-compare-live")}
                    }
                    if after_for_pair.is_some() {
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let _ = send(&InspectorSnapshotDiffRequest {
                                    before_id: before_for_pair.clone(),
                                    after_id: after_for_pair.clone(),
                                    live: false,
                                });
                            },
                            {translate("inspector-compare-selected")}
                        }
                    }
                }
            }

            if state.snapshots.is_empty() {
                div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
                    {translate("inspector-snapshots-empty")}
                }
            } else {
                div { class: "grid gap-2 sm:grid-cols-2",
                    for snap in state.snapshots.iter().cloned() {
                        SnapshotCard {
                            key: "{snap.id}",
                            snap: snap.clone(),
                            is_before: state.compare_before.as_deref() == Some(snap.id.as_str()),
                            is_after: state.compare_after.as_deref() == Some(snap.id.as_str()),
                            current_before: before_id.clone(),
                        }
                    }
                }
            }

            if state.diff_pending {
                div { class: "space-y-2 rounded-xl bg-foreground/[0.025] p-4",
                    Skeleton { class: "h-4 w-48" }
                    Skeleton { class: "h-20 w-full" }
                }
            } else if let Some(diff) = &state.diff {
                DiffPanel { diff: diff.clone() }
            }
        }
    }
}

#[component]
fn SnapshotCard(
    snap: SnapshotSummary,
    is_before: bool,
    is_after: bool,
    current_before: String,
) -> Element {
    let pin_id = snap.id.clone();
    let del_id = snap.id.clone();
    let diff_id = snap.id.clone();
    let pinned = snap.pinned;
    rsx! {
        div { class: "space-y-2 rounded-xl bg-foreground/[0.025] p-3 text-xs",
            div { class: "flex items-center justify-between gap-2",
                span { class: "truncate font-medium text-foreground", "{snap.label}" }
                div { class: "flex items-center gap-1",
                    if is_before {
                        Badge { class: "rounded bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[9px]", "A" }
                    }
                    if is_after {
                        Badge { class: "rounded bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[9px]", "B" }
                    }
                    if pinned {
                        Badge { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 text-[9px]",
                            {translate("inspector-pinned")}
                        }
                    }
                }
            }
            p { class: "font-mono text-[10px] text-muted-foreground",
                "{snap.id} · {snap.entity_count}E · {snap.resource_count}R · {snap.byte_size}B"
            }
            div { class: "flex flex-wrap gap-1.5",
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let before = if current_before.is_empty() || current_before == diff_id {
                            diff_id.clone()
                        } else {
                            current_before.clone()
                        };
                        let after = if before == diff_id {
                            None
                        } else {
                            Some(diff_id.clone())
                        };
                        let _ = send(&InspectorSnapshotDiffRequest {
                            before_id: before,
                            after_id: after.clone(),
                            live: after.is_none(),
                        });
                    },
                    {translate("inspector-diff-action")}
                }
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorSnapshotPinRequest {
                            id: pin_id.clone(),
                            pinned: !pinned,
                        });
                    },
                    if pinned { {translate("inspector-unpin")} } else { {translate("inspector-pin")} }
                }
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorSnapshotDeleteRequest {
                            id: del_id.clone(),
                        });
                    },
                    {translate("common-delete")}
                }
            }
        }
    }
}

#[component]
fn DiffPanel(diff: SnapshotDiff) -> Element {
    let diff_label = format!("{} -> {}", diff.before_id, diff.after_id);
    rsx! {
        div { class: "space-y-3 rounded-xl bg-foreground/[0.025] p-4 text-xs",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                div { class: "flex items-center gap-2 font-mono text-[11px]",
                    span { class: "font-semibold text-foreground", "{diff.before_id} → {diff.after_id}" }
                    Badge { class: "rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] text-emerald-500",
                        "+{diff.added_entities.len()}"
                    }
                    Badge { class: "rounded bg-destructive/15 px-1.5 py-0.5 text-[10px] text-destructive",
                        "-{diff.removed_entities.len()}"
                    }
                    Badge { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 text-[10px] text-foreground",
                        "~{diff.modified_entities.len()}E / ~{diff.modified_resources.len()}R"
                    }
                }
                div { class: "flex items-center gap-1.5",
                    if diff.after_trace_seq > diff.before_trace_seq {
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let _ = send(&InspectorTraceFilterRequest {
                                    boundary: None,
                                    search: String::new(),
                                    entity: None,
                                    from_seq: Some(diff.before_trace_seq.saturating_add(1)),
                                    to_seq: Some(diff.after_trace_seq),
                                });
                                let _ = send(&InspectorSelectViewRequest {
                                    view: InspectorView::Timeline,
                                });
                            },
                            {translate("inspector-trace-view-between")}
                        }
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorAgentActionRequest {
                                kind: AgentPromptKind::Diagnose,
                                target_label: diff_label.clone(),
                            });
                        },
                        {translate("inspector-agent-diagnose")}
                    }
                }
            }
            for entity in diff.modified_entities {
                details { key: "{entity.key}", class: "rounded-lg bg-foreground/[0.03] px-3 py-2", open: true,
                    summary { class: "cursor-pointer font-mono text-[11px] font-medium text-foreground",
                        "{entity.name} ({entity.components.len()})"
                    }
                    div { class: "mt-2 space-y-2",
                        for comp in entity.components {
                            div { key: "{comp.name}", class: "space-y-1 font-mono text-[10px]",
                                p { class: "text-muted-foreground", "{comp.name}" }
                                if let Some(before) = comp.before_json {
                                    pre { class: "overflow-x-auto rounded bg-destructive/10 p-1.5 text-destructive", "- {before}" }
                                }
                                if let Some(after) = comp.after_json {
                                    pre { class: "overflow-x-auto rounded bg-emerald-500/10 p-1.5 text-emerald-500", "+ {after}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
