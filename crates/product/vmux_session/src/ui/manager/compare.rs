use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::textarea::Textarea;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::SessionsCompare;

const COMPARE_PROVIDERS: [(&str, &str); 4] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("gemini", "Gemini CLI"),
    ("mistral-vibe", "Mistral Vibe"),
];

#[component]
pub(super) fn CompareSessionsDialog(mut open: Signal<bool>) -> Element {
    let mut selected = use_signal(|| vec!["claude".to_string(), "codex".to_string()]);
    let mut prompt = use_signal(String::new);
    let mut cwd = use_signal(String::new);

    let count = selected.read().len();
    let can_submit = (2..=4).contains(&count) && !prompt.read().trim().is_empty();

    rsx! {
        DialogRoot {
            open: open(),
            on_open_change: move |next| open.set(next),
            DialogContent { class: "max-w-lg".to_string(),
                div { class: "flex flex-col gap-1",
                    DialogTitle { {translate("sessions-compare-title")} }
                    DialogDescription { {translate("sessions-compare-description")} }
                }
                div { class: "flex flex-col gap-3 py-2",
                    div { class: "flex flex-wrap gap-1.5",
                        for (id, label) in COMPARE_PROVIDERS {
                            {
                                let active = selected.read().iter().any(|item| item == id);
                                let provider_id = id.to_string();
                                rsx! {
                                    Button {
                                        key: "{id}",
                                        variant: if active { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                                        size: ButtonSize::Sm,
                                        onclick: move |_| {
                                            let mut list = selected.write();
                                            if let Some(pos) = list.iter().position(|item| item == &provider_id) {
                                                list.remove(pos);
                                            } else if list.len() < 4 {
                                                list.push(provider_id.clone());
                                            }
                                        },
                                        "{label}"
                                    }
                                }
                            }
                        }
                    }
                    Input {
                        value: cwd(),
                        size: InputSize::Sm,
                        placeholder: translate("sessions-compare-cwd-placeholder"),
                        oninput: move |event: FormEvent| cwd.set(event.value()),
                    }
                    Textarea {
                        value: prompt(),
                        rows: 4,
                        placeholder: translate("sessions-compare-prompt-placeholder"),
                        oninput: move |event: FormEvent| prompt.set(event.value()),
                    }
                }
                div { class: "flex justify-end gap-2 pt-2",
                    Button {
                        variant: ButtonVariant::Secondary,
                        onclick: move |_| open.set(false),
                        {translate("common-cancel")}
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        disabled: !can_submit,
                        onclick: move |_| {
                            let _ = send(&SessionsCompare {
                                prompt: prompt.read().trim().to_string(),
                                agents: selected.read().clone(),
                                cwd: cwd.read().trim().to_string(),
                            });
                            prompt.set(String::new());
                            open.set(false);
                        },
                        {translate("sessions-compare-launch")}
                    }
                }
            }
        }
    }
}
