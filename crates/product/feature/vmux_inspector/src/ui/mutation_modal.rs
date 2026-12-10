use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{ComponentValueRow, MutationActor, MutationRecord};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};
use vmux_ui::components::textarea::Textarea;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::{InspectorMutateComponentRequest, InspectorRollbackMutationRequest};

#[component]
pub(super) fn ComponentMutationControls(
    runtime_label: String,
    entity_bits: u64,
    entity_name: String,
    comp: ComponentValueRow,
) -> Element {
    let target = (runtime_label.clone(), entity_bits, comp.id);
    let mut synced_target = use_signal(|| target.clone());
    let mut editing = use_signal(|| false);
    let mut confirming = use_signal(|| false);
    let mut draft = use_signal(|| comp.value_json.clone());
    if *synced_target.peek() != target {
        editing.set(false);
        confirming.set(false);
        draft.set(comp.value_json.clone());
        synced_target.set(target);
    }
    let before_json = comp.value_json.clone();
    let comp_name = comp.name.clone();
    let short_name = comp.short_name.clone();

    if !comp.reflected || comp.redacted {
        return rsx! {};
    }

    rsx! {
        div { class: "mt-2 space-y-2",
            if !editing() {
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        draft.set(before_json.clone());
                        editing.set(true);
                        confirming.set(false);
                    },
                    {translate("inspector-mutation-edit")}
                }
            } else {
                Textarea {
                    class: "font-mono text-[10px] leading-4",
                    rows: "5",
                    value: "{draft()}",
                    oninput: move |evt: FormEvent| draft.set(evt.value()),
                }
                div { class: "flex flex-wrap gap-1.5",
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Xs,
                        onclick: move |_| confirming.set(true),
                        {translate("inspector-mutation-review")}
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            editing.set(false);
                            confirming.set(false);
                        },
                        {translate("inspector-mutation-cancel")}
                    }
                }
            }

            DialogRoot {
                open: confirming(),
                on_open_change: Callback::new(move |open| confirming.set(open)),
                DialogContent { class: "max-w-xl gap-3 p-4 text-left text-xs",
                    header { class: "space-y-1",
                        DialogTitle { class: "text-sm font-semibold",
                            {translate("inspector-mutation-confirm-title")}
                        }
                        DialogDescription { class: "text-xs",
                            {translate("inspector-mutation-confirm-desc")}
                        }
                    }
                    dl { class: "grid grid-cols-[6rem_1fr] gap-y-1 font-mono text-[10px]",
                        dt { class: "text-muted-foreground", {translate("inspector-mutation-runtime")} }
                        dd { class: "text-foreground", "{runtime_label}" }
                        dt { class: "text-muted-foreground", {translate("inspector-mutation-entity")} }
                        dd { class: "text-foreground", "{entity_name} ({entity_bits})" }
                        dt { class: "text-muted-foreground", {translate("inspector-mutation-component")} }
                        dd { class: "break-all text-foreground", "{short_name}" }
                        dt { class: "text-muted-foreground", {translate("inspector-mutation-actor")} }
                        dd { class: "text-foreground", "Human" }
                    }
                    div { class: "grid gap-2 sm:grid-cols-2",
                        div { class: "space-y-1",
                            p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground",
                                {translate("inspector-mutation-before")}
                            }
                            pre { class: "max-h-40 overflow-auto whitespace-pre-wrap rounded-md bg-foreground/[0.04] p-2 font-mono text-[10px] text-muted-foreground",
                                "{comp.value_json}"
                            }
                        }
                        div { class: "space-y-1",
                            p { class: "text-[10px] font-medium uppercase tracking-wider text-warning",
                                {translate("inspector-mutation-after")}
                            }
                            pre { class: "max-h-40 overflow-auto whitespace-pre-wrap rounded-md bg-warning/10 p-2 font-mono text-[10px] text-foreground",
                                "{draft()}"
                            }
                        }
                    }
                    div { class: "flex justify-end gap-2 pt-1",
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Xs,
                            onclick: move |_| confirming.set(false),
                            {translate("inspector-mutation-cancel")}
                        }
                        Button {
                            variant: ButtonVariant::Destructive,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let _ = send(&InspectorMutateComponentRequest {
                                    entity: entity_bits,
                                    component_name: comp_name.clone(),
                                    field_path: String::new(),
                                    new_value_json: draft(),
                                    actor: MutationActor::Human,
                                });
                                confirming.set(false);
                                editing.set(false);
                            },
                            {translate("inspector-mutation-apply")}
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn MutationHistoryPanel(mutations: Vec<MutationRecord>) -> Element {
    if mutations.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "space-y-1.5 rounded-xl bg-foreground/[0.025] p-3 text-xs",
            p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                {translate("inspector-mutation-history")}
            }
            for item in mutations {
                {
                    let mutation_id = item.mutation_id.clone();
                    let rolled_back = item.rolled_back;
                    rsx! {
                        div {
                            key: "{item.mutation_id}",
                            class: "flex flex-wrap items-center justify-between gap-2 rounded-lg bg-foreground/[0.03] px-2.5 py-1.5",
                            div { class: "min-w-0 space-y-0.5",
                                p { class: "truncate font-mono text-[11px] text-foreground",
                                    "{item.short_name} · #{item.entity}"
                                }
                                p { class: "font-mono text-[10px] text-muted-foreground",
                                    "{item.mutation_id} · {item.snapshot_id}"
                                }
                            }
                            if rolled_back {
                                Badge { class: "rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[9px] text-muted-foreground",
                                    {translate("inspector-mutation-rolled-back")}
                                }
                            } else {
                                Button {
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Xs,
                                    onclick: move |_| {
                                        let _ = send(&InspectorRollbackMutationRequest {
                                            mutation_id: mutation_id.clone(),
                                            actor: MutationActor::Human,
                                        });
                                    },
                                    {translate("inspector-mutation-rollback")}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
