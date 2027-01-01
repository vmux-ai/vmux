use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{ConfirmDialog, DialogContent, DialogRoot, DialogTitle};
use vmux_ui::components::field::{FieldLayout, FormField};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::i18n::translate;

use crate::{ChangeOperation, Snapshot};

use super::controls::{Controls, Intent};
use super::details::ErrorText;

#[component]
pub(super) fn Preferences(onclose: EventHandler<()>) -> Element {
    let controls = use_context::<Controls>();
    let state = controls.state;
    let initial = state.peek();
    let mut cpus = use_signal(|| initial.cpus.to_string());
    let mut memory = use_signal(|| initial.memory_mib.to_string());
    let mut shared = use_signal(|| initial.shared_directory.clone());
    let mut submitted = use_signal(|| None::<u64>);
    use_effect(move || {
        if let Some(revision) = submitted()
            && state().configuration_revision >= revision
        {
            onclose.call(());
        }
    });
    let snapshot = Snapshot::from(controls);
    let locked = snapshot.running || snapshot.busy;
    let valid = cpus().parse::<u8>().is_ok_and(|value| value > 0)
        && memory().parse::<u32>().is_ok_and(|value| value >= 512)
        && !shared().trim().is_empty();
    rsx! {
        DialogRoot { open: true, on_open_change: move |next: bool| { if !next { onclose.call(()); } },
            DialogContent { class: "max-w-[min(480px,calc(100vw-2rem))] p-4 sm:p-5",
                DialogTitle { {translate("container-settings")} }
                if snapshot.running {
                    p { class: "text-xs text-muted-foreground/70", {translate("container-settings-running")} }
                }
                div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                    FormField {
                        label: translate("container-cpus"),
                        html_for: "vmux-container-cpus".to_string(),
                        layout: FieldLayout::Stacked,
                        Input { id: "vmux-container-cpus", size: InputSize::Sm, r#type: "number", class: "w-full", min: "1", value: cpus(), disabled: locked, oninput: move |event: FormEvent| cpus.set(event.value()) }
                    }
                    FormField {
                        label: translate("container-memory"),
                        html_for: "vmux-container-memory".to_string(),
                        layout: FieldLayout::Stacked,
                        Input { id: "vmux-container-memory", size: InputSize::Sm, r#type: "number", class: "w-full", min: "512", step: "256", value: memory(), disabled: locked, oninput: move |event: FormEvent| memory.set(event.value()) }
                    }
                }
                FormField {
                    label: translate("container-shared-directory"),
                    html_for: "vmux-container-shared".to_string(),
                    layout: FieldLayout::Stacked,
                    Input { id: "vmux-container-shared", size: InputSize::Sm, class: "w-full", value: shared(), disabled: locked, oninput: move |event: FormEvent| shared.set(event.value()) }
                }
                if !snapshot.error.is_empty() { p { class: "text-xs text-destructive", ErrorText { message: snapshot.error.clone() } } }
                details { class: "text-xs text-muted-foreground/70",
                    summary { class: "cursor-pointer py-2", {translate("container-connection")} }
                    code { class: "block break-all rounded-md bg-foreground/[0.04] p-2 text-[10px]", "unix://{snapshot.socket}" }
                    div { class: "mt-2 flex justify-end", Button { size: ButtonSize::Sm, variant: ButtonVariant::Ghost, onclick: move |_| { controls.callbacks.on_refresh_engine_logs.call(()); }, {translate("container-refresh-logs")} } }
                    if !snapshot.logs.is_empty() { pre { class: "mt-2 max-h-40 overflow-auto whitespace-pre-wrap text-[10px]", "{snapshot.logs}" } }
                }
                div { class: "flex justify-end gap-2",
                    if locked {
                        Button { size: ButtonSize::Sm, variant: ButtonVariant::Secondary, onclick: move |_| onclose.call(()), {translate("common-close")} }
                    } else {
                        Button { size: ButtonSize::Sm, variant: ButtonVariant::Secondary, onclick: move |_| onclose.call(()), {translate("container-cancel")} }
                        Button { size: ButtonSize::Sm, disabled: !valid,
                            onclick: move |_| {
                                submitted.set(Some(state().configuration_revision + 1));
                                controls.callbacks.on_save_settings.call((
                                    shared(),
                                    cpus().parse().unwrap_or(0),
                                    memory().parse().unwrap_or(0),
                                ));
                            },
                            {translate("container-save")}
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn DeleteDialog(ids: Vec<String>, onclose: EventHandler<()>) -> Element {
    let controls = use_context::<Controls>();
    rsx! {
        ConfirmDialog {
            open: true,
            title: translate("container-delete-title"),
            description: translate("container-delete-description"),
            cancel_label: translate("container-cancel"),
            confirm_label: translate("container-delete"),
            button_size: ButtonSize::Sm,
            cancel_variant: ButtonVariant::Secondary,
            class: "max-w-[min(420px,calc(100vw-2rem))] p-4 sm:p-5".to_string(),
            on_confirm: move |_| {
                let _ = Controls::from((
                    controls,
                    Intent::Containers {
                        ids: ids.clone(),
                        operation: ChangeOperation::Remove,
                    },
                ));
                onclose.call(());
            },
            on_cancel: move |_| onclose.call(()),
        }
    }
}
