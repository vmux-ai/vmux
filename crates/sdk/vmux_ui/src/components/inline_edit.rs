use crate::{
    focus::{Caret, FocusClaim},
    ime::{ImeComposition, ImeKeyHandled, use_ime_guard},
    platform::Platform,
};
use dioxus::prelude::*;

#[component]
pub fn EditableText(
    value: String,
    editing: Signal<bool>,
    draft: Signal<String>,
    display_class: String,
    input_class: String,
    title: String,
    #[props(default)] placeholder: String,
    #[props(default)] empty_display: String,
    #[props(default = true)] caret_at_end: bool,
    #[props(default)] multiline: bool,
    #[props(default)] allow_empty: bool,
    #[props(default = true)] trim: bool,
    #[props(default)] on_active_change: Option<EventHandler<bool>>,
    on_commit: EventHandler<String>,
) -> Element {
    let mut editing = editing;
    let mut draft = draft;
    let mut optimistic = use_signal(|| None::<OptimisticText>);
    let mut optimistic_generation = use_signal(|| 0u64);
    let trigger_id =
        use_hook(|| format!("vmux-editable-text-{}", dioxus::core::current_scope_id().0));
    let observed_value = value.clone();
    use_effect(use_reactive!(|observed_value| {
        let acknowledged = {
            let pending = optimistic.peek();
            pending.as_ref().is_some_and(|pending| {
                pending.expected == observed_value || pending.baseline != observed_value
            })
        };
        if acknowledged {
            optimistic.set(None);
        }
    }));
    let display_value = optimistic
        .read()
        .as_ref()
        .map(|pending| pending.expected.clone())
        .unwrap_or_else(|| value.clone());
    let mut latest_display = use_hook(|| CopyValue::new(display_value.clone()));
    if *latest_display.peek() != display_value {
        latest_display.set(display_value.clone());
    }
    let mut activated = use_signal(|| false);
    use_effect(move || {
        let active = editing();
        if active == *activated.peek() {
            return;
        }
        activated.set(active);
        if active {
            draft.set(latest_display.peek().clone());
        }
    });
    let accessible_label = format!("{title}: {display_value}");
    if editing() {
        let cancel_value = display_value.clone();
        let committed_value = if trim {
            display_value.trim().to_string()
        } else {
            display_value.clone()
        };
        let restore_trigger_id = trigger_id.clone();
        if multiline {
            return rsx! {
                InlineTextarea {
                    draft,
                    class: input_class,
                    placeholder,
                    aria_label: accessible_label,
                    allow_empty,
                    trim,
                    on_active_change,
                    restore_focus_id: trigger_id.clone(),
                    on_focus_return: move |()| {
                        let id = restore_trigger_id.clone();
                        spawn(async move {
                            Platform::Sleep(0).await;
                            () = <()>::from(FocusClaim::from(id));
                        });
                    },
                    on_commit: move |value: String| {
                        editing.set(false);
                        if value != committed_value {
                            let generation = *optimistic_generation.peek() + 1;
                            optimistic_generation.set(generation);
                            optimistic.set(Some(OptimisticText {
                                expected: value.clone(),
                                baseline: committed_value.clone(),
                                generation,
                            }));
                            spawn(async move {
                                Platform::Sleep(1_500).await;
                                if optimistic
                                    .peek()
                                    .as_ref()
                                    .is_some_and(|pending| pending.generation == generation)
                                {
                                    optimistic.set(None);
                                }
                            });
                            on_commit.call(value);
                        }
                    },
                    on_cancel: move |_| {
                        draft.set(cancel_value.clone());
                        editing.set(false);
                    },
                }
            };
        }
        return rsx! {
            InlineEdit {
                draft,
                class: input_class,
                placeholder,
                aria_label: accessible_label,
                caret_at_end,
                allow_empty,
                trim,
                on_active_change,
                restore_focus_id: trigger_id.clone(),
                on_focus_return: move |()| {
                    let id = restore_trigger_id.clone();
                    spawn(async move {
                        Platform::Sleep(0).await;
                        () = <()>::from(FocusClaim::from(id));
                    });
                },
                on_commit: move |value: String| {
                    editing.set(false);
                    if value != committed_value {
                        let generation = *optimistic_generation.peek() + 1;
                        optimistic_generation.set(generation);
                        optimistic.set(Some(OptimisticText {
                            expected: value.clone(),
                            baseline: committed_value.clone(),
                            generation,
                        }));
                        spawn(async move {
                            Platform::Sleep(1_500).await;
                            if optimistic
                                .peek()
                                .as_ref()
                                .is_some_and(|pending| pending.generation == generation)
                            {
                                optimistic.set(None);
                            }
                        });
                        on_commit.call(value);
                    }
                },
                on_cancel: move |_| {
                    draft.set(cancel_value.clone());
                    editing.set(false);
                },
            }
        };
    }
    let edit_value = display_value.clone();
    let keyboard_value = display_value.clone();
    let rendered_value = if display_value.is_empty() {
        empty_display
    } else {
        display_value.clone()
    };
    rsx! {
        button {
            id: "{trigger_id}",
            r#type: "button",
            class: display_class,
            title: title.clone(),
            aria_label: accessible_label,
            onclick: move |event| {
                event.prevent_default();
                event.stop_propagation();
                draft.set(edit_value.clone());
                editing.set(true);
            },
            onkeydown: move |event| {
                let activates = match event.key() {
                    Key::Enter => true,
                    Key::Character(value) => value == " ",
                    _ => false,
                };
                if !activates {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                draft.set(keyboard_value.clone());
                editing.set(true);
            },
            onpointerdown: move |event| event.stop_propagation(),
            "{rendered_value}"
        }
    }
}

#[derive(Clone, PartialEq)]
struct OptimisticText {
    expected: String,
    baseline: String,
    generation: u64,
}

#[component]
pub fn InlineEdit(
    draft: Signal<String>,
    class: String,
    #[props(default)] placeholder: String,
    aria_label: String,
    #[props(default = true)] caret_at_end: bool,
    #[props(default)] allow_empty: bool,
    #[props(default = true)] trim: bool,
    #[props(default)] on_active_change: Option<EventHandler<bool>>,
    #[props(default)] restore_focus_id: Option<String>,
    #[props(default)] on_focus_return: Option<EventHandler<()>>,
    on_commit: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut controller = use_inline_editing_controller(
        draft,
        allow_empty,
        trim,
        on_active_change,
        InlineEditFocus {
            id: restore_focus_id,
            on_return: on_focus_return,
        },
        on_commit,
        on_cancel,
    );
    let id = use_hook(|| format!("vmux-inline-edit-{}", dioxus::core::current_scope_id().0));
    rsx! {
        input {
            id: "{id}",
            r#type: "text",
            class,
            placeholder,
            aria_label,
            value: "{draft}",
            autofocus: true,
            autocomplete: "off",
            autocapitalize: "off",
            autocorrect: "off",
            spellcheck: "false",
            onclick: move |event: Event<MouseData>| event.stop_propagation(),
            onpointerdown: move |event: Event<PointerData>| event.stop_propagation(),
            oncontextmenu: move |event: Event<MouseData>| {
                event.stop_propagation();
            },
            onmounted: move |event: Event<MountedData>| {
                controller.activate.call((event, Some(id.clone()), caret_at_end));
            },
            oninput: move |event| controller.draft.set(event.value()),
            oncompositionstart: move |_| {
                let _ = ImeComposition::from((controller.ime, true));
            },
            oncompositionend: move |_| {
                let _ = ImeComposition::from((controller.ime, false));
            },
            onkeydown: move |event: Event<KeyboardData>| {
                event.stop_propagation();
                if ImeKeyHandled::from((controller.ime, &event)).0 {
                    return;
                }
                match event.key() {
                    Key::Enter => {
                        event.prevent_default();
                        controller.commit.call(true);
                    }
                    Key::Escape => {
                        event.prevent_default();
                        controller.cancel.call(true);
                    }
                    _ => {}
                }
            },
            onblur: move |_| controller.commit.call(false),
        }
    }
}

#[component]
pub fn InlineTextarea(
    draft: Signal<String>,
    class: String,
    #[props(default)] placeholder: String,
    aria_label: String,
    #[props(default)] allow_empty: bool,
    #[props(default = true)] trim: bool,
    #[props(default)] on_active_change: Option<EventHandler<bool>>,
    #[props(default)] restore_focus_id: Option<String>,
    #[props(default)] on_focus_return: Option<EventHandler<()>>,
    on_commit: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut controller = use_inline_editing_controller(
        draft,
        allow_empty,
        trim,
        on_active_change,
        InlineEditFocus {
            id: restore_focus_id,
            on_return: on_focus_return,
        },
        on_commit,
        on_cancel,
    );
    let id = use_hook(|| format!("vmux-inline-edit-{}", dioxus::core::current_scope_id().0));
    rsx! {
        textarea {
            id: "{id}",
            class,
            placeholder,
            aria_label,
            value: "{draft}",
            autofocus: true,
            autocomplete: "off",
            autocapitalize: "off",
            autocorrect: "off",
            spellcheck: "false",
            onclick: move |event: Event<MouseData>| event.stop_propagation(),
            onpointerdown: move |event: Event<PointerData>| event.stop_propagation(),
            oncontextmenu: move |event: Event<MouseData>| event.stop_propagation(),
            onmounted: move |event: Event<MountedData>| {
                controller.activate.call((event, None, false));
            },
            oninput: move |event| controller.draft.set(event.value()),
            oncompositionstart: move |_| {
                let _ = ImeComposition::from((controller.ime, true));
            },
            oncompositionend: move |_| {
                let _ = ImeComposition::from((controller.ime, false));
            },
            onkeydown: move |event: Event<KeyboardData>| {
                event.stop_propagation();
                if ImeKeyHandled::from((controller.ime, &event)).0 || event.key() != Key::Escape {
                    return;
                }
                event.prevent_default();
                controller.cancel.call(true);
            },
            onblur: move |_| controller.commit.call(false),
        }
    }
}

#[derive(Clone, Copy)]
struct InlineEditingController {
    draft: Signal<String>,
    ime: crate::ime::ImeGuard,
    activate: Callback<(Event<MountedData>, Option<String>, bool)>,
    commit: Callback<bool>,
    cancel: Callback<bool>,
}

struct InlineEditFocus {
    id: Option<String>,
    on_return: Option<EventHandler<()>>,
}

fn use_inline_editing_controller(
    draft: Signal<String>,
    allow_empty: bool,
    trim: bool,
    active: Option<EventHandler<bool>>,
    focus: InlineEditFocus,
    commit_handler: EventHandler<String>,
    cancel_handler: EventHandler<()>,
) -> InlineEditingController {
    let mut finished = use_signal(|| false);
    let ime = use_ime_guard();
    let focus_id = use_hook(|| CopyValue::new(focus.id));
    let on_focus_return = focus.on_return;
    let activate = use_callback(
        move |(event, id, caret_at_end): (Event<MountedData>, Option<String>, bool)| {
            if let Some(callback) = active {
                callback.call(true);
            }
            spawn(async move {
                let _ = event.data().set_focus(true).await;
                if caret_at_end && let Some(id) = id {
                    () = <()>::from(FocusClaim {
                        caret: Caret::ToEnd,
                        ..FocusClaim::from(id)
                    });
                }
            });
        },
    );
    let commit = use_callback(move |restore_focus: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let value = if trim {
            draft().trim().to_string()
        } else {
            draft()
        };
        if value.is_empty() && !allow_empty {
            cancel_handler.call(());
        } else {
            commit_handler.call(value);
        }
        if restore_focus {
            if let Some(handler) = on_focus_return {
                handler.call(());
            } else if let Some(id) = focus_id.peek().clone() {
                spawn(async move {
                    Platform::Sleep(0).await;
                    () = <()>::from(FocusClaim::from(id));
                });
            }
        }
    });
    let cancel = use_callback(move |restore_focus: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        cancel_handler.call(());
        if restore_focus {
            if let Some(handler) = on_focus_return {
                handler.call(());
            } else if let Some(id) = focus_id.peek().clone() {
                spawn(async move {
                    Platform::Sleep(0).await;
                    () = <()>::from(FocusClaim::from(id));
                });
            }
        }
    });
    use_drop(move || {
        if let Some(callback) = active {
            callback.call(false);
        }
    });
    InlineEditingController {
        draft,
        ime,
        activate,
        commit,
        cancel,
    }
}
