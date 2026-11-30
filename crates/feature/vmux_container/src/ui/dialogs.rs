use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};
use vmux_ui::components::input::Input;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{ContainerChangeOperation, ContainerLogsRequest, ContainerSettingsRequest};

use super::controls::Controls;
use super::details::ErrorText;

#[component]
pub(super) fn Preferences(onclose: EventHandler<()>) -> Element {
    let controls = Controls::current();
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
    let snapshot = controls.snapshot();
    let locked = snapshot.running || snapshot.busy;
    let valid = cpus().parse::<u8>().is_ok_and(|value| value > 0)
        && memory().parse::<u32>().is_ok_and(|value| value >= 512)
        && !shared().trim().is_empty();
    rsx! {
        DialogRoot { open: true, on_open_change: move |next: bool| { if !next { onclose.call(()); } }, attributes: vec![],
            DialogContent { class: "max-w-[480px] p-5", attributes: vec![],
                DialogTitle { attributes: vec![], {translate("container-settings")} }
                if snapshot.running {
                    p { class: "text-xs text-muted-foreground/70", {translate("container-settings-running")} }
                }
                div { class: "grid grid-cols-2 gap-4",
                    label { class: "space-y-1.5", span { class: "text-xs", {translate("container-cpus")} }
                        Input { r#type: "number", class: "w-full", min: "1", value: cpus(), disabled: locked, oninput: move |event: FormEvent| cpus.set(event.value()) }
                    }
                    label { class: "space-y-1.5", span { class: "text-xs", {translate("container-memory")} }
                        Input { r#type: "number", class: "w-full", min: "512", step: "256", value: memory(), disabled: locked, oninput: move |event: FormEvent| memory.set(event.value()) }
                    }
                }
                label { class: "space-y-1.5", span { class: "text-xs", {translate("container-shared-directory")} }
                    Input { class: "w-full text-xs", value: shared(), disabled: locked, oninput: move |event: FormEvent| shared.set(event.value()) }
                }
                if !snapshot.error.is_empty() { p { class: "text-xs text-destructive", ErrorText { message: snapshot.error.clone() } } }
                details { class: "text-xs text-muted-foreground/70",
                    summary { class: "cursor-pointer py-2", {translate("container-connection")} }
                    code { class: "block break-all rounded-md bg-foreground/[0.04] p-2 text-[10px]", "unix://{snapshot.socket}" }
                    div { class: "mt-2 flex justify-end", Button { size: ButtonSize::Sm, variant: ButtonVariant::Ghost, onclick: move |_| { let _ = send(&ContainerLogsRequest); }, {translate("container-refresh-logs")} } }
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
                                let _ = send(&ContainerSettingsRequest { shared_directory: shared(), cpus: cpus().parse().unwrap_or(0), memory_mib: memory().parse().unwrap_or(0) });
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
    let controls = Controls::current();
    rsx! {
        DialogRoot { open: true, on_open_change: move |next: bool| { if !next { onclose.call(()); } }, attributes: vec![],
            DialogContent { class: "max-w-[420px] p-5", attributes: vec![],
                DialogTitle { attributes: vec![], {translate("container-delete-title")} }
                DialogDescription { attributes: vec![], {translate("container-delete-description")} }
                div { class: "flex justify-end gap-2",
                    Button { size: ButtonSize::Sm, variant: ButtonVariant::Secondary, onclick: move |_| onclose.call(()), {translate("container-cancel")} }
                    Button { size: ButtonSize::Sm, variant: ButtonVariant::Destructive, onclick: move |_| { controls.containers(ids.clone(), ContainerChangeOperation::Remove); onclose.call(()); }, {translate("container-delete")} }
                }
            }
        }
    }
}
