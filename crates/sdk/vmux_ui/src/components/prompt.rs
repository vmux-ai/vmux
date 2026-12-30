use dioxus::core::current_scope_id;
use dioxus::prelude::*;

use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::components::choice::ChoiceKey;
use crate::components::composer::ComposerButton;
use crate::components::progress::LoadingIcon;
use crate::i18n::translate;
use crate::icon::LineIcon;
use crate::transport::HostEffect;

#[component]
pub fn ConversationPrompt(
    #[props(default)] question: Option<String>,
    #[props(default)] hint: String,
    #[props(default)] actions: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        section { class: "flex min-w-0 flex-col gap-2 text-inherit",
            if let Some(question) = question {
                p { class: "text-sm font-medium leading-relaxed", {question} }
            }
            if !hint.is_empty() {
                p { class: "text-xs leading-relaxed opacity-65", {hint} }
            }
            {children}
            if let Some(actions) = actions { {actions} }
        }
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct PromptOption {
    pub value: String,
    pub label: String,
    pub description: String,
    pub disabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptSelectionMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Clone, PartialEq)]
pub struct PromptSelectionChange {
    pub value: String,
    pub mode: PromptSelectionMode,
}

#[component]
pub fn PromptSelection(
    label: String,
    options: Vec<PromptOption>,
    selected: Vec<String>,
    #[props(default)] mode: PromptSelectionMode,
    #[props(default)] disabled: bool,
    #[props(default)] numbered: bool,
    #[props(default)] leading: Vec<Element>,
    #[props(default)] trailing: Vec<Element>,
    #[props(default = "max-h-64".to_string())] viewport_class: String,
    on_change: EventHandler<PromptSelectionChange>,
) -> Element {
    let name = format!("prompt-selection-{}", current_scope_id().0);
    let keyboard_options = options.clone();
    let focus_group = numbered && selected.is_empty();
    let reveal = if mode == PromptSelectionMode::Single {
        options
            .iter()
            .position(|option| selected.contains(&option.value))
            .map(|index| format!("{name}-row-{index}"))
    } else {
        None
    };
    use_effect(use_reactive!(|reveal| {
        if let Some(id) = reveal {
            let _ = bool::from(HostEffect::ScrollIntoView { element: id });
        }
    }));
    rsx! {
        fieldset {
            class: "min-w-0 border-0 p-0",
            role: if mode == PromptSelectionMode::Single { "radiogroup" } else { "group" },
            aria_label: label,
            tabindex: if focus_group { "0" } else { "-1" },
            onmounted: move |event| {
                if focus_group && !disabled {
                    spawn(async move { let _ = event.data().set_focus(true).await; });
                }
            },
            onkeydown: move |event| {
                if !numbered || disabled { return; }
                let Ok(ChoiceKey::Number(index)) = ChoiceKey::try_from((&event, true)) else { return; };
                let Some(option) = keyboard_options.get(index) else { return; };
                if option.disabled { return; }
                event.prevent_default();
                event.stop_propagation();
                on_change.call(PromptSelectionChange { value: option.value.clone(), mode });
            },
            div { class: "flex flex-col gap-0.5 overflow-y-auto overscroll-contain {viewport_class}",
                for (index, option) in options.into_iter().enumerate() {
                    {
                        let checked = selected.contains(&option.value);
                        let unavailable = disabled || option.disabled;
                        let value = option.value.clone();
                        rsx! {
                            label {
                                key: "prompt-{option.value}",
                                id: format!("{name}-row-{index}"),
                                class: if numbered && unavailable {
                                    "group/choice flex min-h-9 shrink-0 cursor-not-allowed items-center gap-3 px-3 py-1.5 opacity-45"
                                } else if numbered {
                                    "group/choice flex min-h-9 shrink-0 cursor-pointer items-center gap-3 px-3 py-1.5"
                                } else if unavailable {
                                    "flex min-h-9 shrink-0 cursor-not-allowed items-center gap-3 rounded-lg px-3 py-1.5 opacity-45"
                                } else if checked {
                                    "flex min-h-9 shrink-0 cursor-pointer items-center gap-3 rounded-lg bg-primary-subtle px-3 py-1.5 transition-colors focus-within:outline focus-within:outline-2 focus-within:outline-primary motion-reduce:transition-none"
                                } else {
                                    "flex min-h-9 shrink-0 cursor-pointer items-center gap-3 rounded-lg px-3 py-1.5 transition-colors hover:bg-background/[0.04] focus-within:outline focus-within:outline-2 focus-within:outline-primary motion-reduce:transition-none"
                                },
                                if numbered {
                                    span {
                                        aria_hidden: "true",
                                        class: if checked {
                                            "vmux-primary-fill flex size-6 shrink-0 items-center justify-center rounded-md text-xs font-semibold tabular-nums group-focus-within/choice:ring-2 group-focus-within/choice:ring-primary-border group-focus-within/choice:ring-offset-2 group-focus-within/choice:ring-offset-card"
                                        } else {
                                            "flex size-6 shrink-0 items-center justify-center rounded-md text-xs font-medium tabular-nums text-muted-foreground group-hover/choice:text-foreground"
                                        },
                                        "{index + 1}"
                                    }
                                }
                                input {
                                    r#type: if mode == PromptSelectionMode::Single { "radio" } else { "checkbox" },
                                    name: name.clone(),
                                    value: option.value.clone(),
                                    aria_label: option.label.clone(),
                                    checked,
                                    disabled: unavailable,
                                    class: if numbered { "sr-only" } else { "size-4 shrink-0 cursor-inherit accent-[var(--primary-action-start)]" },
                                    onmounted: move |event| {
                                        if numbered && checked && !unavailable {
                                            spawn(async move { let _ = event.data().set_focus(true).await; });
                                        }
                                    },
                                    onchange: move |_| {
                                        if !unavailable {
                                    on_change.call(PromptSelectionChange { value: value.clone(), mode });
                                        }
                                    },
                                }
                                if let Some(icon) = leading.get(index) { {icon.clone()} }
                                span { class: "flex min-w-0 flex-1 flex-col gap-0.5",
                                    span { class: "text-sm font-medium", {option.label.clone()} }
                                    if !option.description.is_empty() {
                                        span { class: "text-xs leading-relaxed opacity-60", {option.description} }
                                    }
                                }
                                if let Some(detail) = trailing.get(index) { {detail.clone()} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PromptConfirmation(
    #[props(default = translate("common-confirm"))] confirm_label: String,
    on_confirm: EventHandler<()>,
    #[props(default = true)] enabled: bool,
    #[props(default)] pending: bool,
    #[props(default)] sender: bool,
    #[props(default)] accent_gradient: String,
    #[props(default = Some(translate("common-cancel")))] cancel_label: Option<String>,
    #[props(default)] on_cancel: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        div { class: if on_cancel.is_some() { "flex flex-wrap items-center justify-between gap-2" } else { "flex flex-wrap items-center justify-end gap-2" },
            if let (Some(label), Some(on_cancel)) = (cancel_label, on_cancel) {
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    r#type: "button",
                    class: "min-h-8 [color:inherit] [&:hover]:bg-background/5",
                    aria_label: label.clone(),
                    onclick: move |_| on_cancel.call(()),
                    {label}
                }
            }
            if sender {
                ComposerButton {
                    action_title: confirm_label.clone(), label: Some(confirm_label), icon: Some(LineIcon::Play),
                    icon_class: "[&_path]:fill-current".to_string(), accent_gradient, enabled: enabled && !pending,
                    on_action: move |_| { if enabled && !pending { on_confirm.call(()); } },
                }
            } else {
            Button {
                size: ButtonSize::Sm,
                r#type: "button",
                class: "min-h-8",
                aria_label: confirm_label.clone(),
                aria_busy: pending,
                disabled: !enabled || pending,
                onclick: move |_| {
                    if enabled && !pending {
                        on_confirm.call(());
                    }
                },
                if pending { LoadingIcon { class: "size-3.5".to_string() } }
                {confirm_label}
            }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Mutation, Mutations, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedFormData, SerializedHtmlEventConverter,
        SerializedKeyboardData, SerializedMouseData,
    };
    use std::{cell::RefCell, rc::Rc};

    type Records = Rc<RefCell<Vec<(String, Vec<String>)>>>;

    #[component]
    fn Fixture(mode: PromptSelectionMode, pending: bool, records: Records) -> Element {
        let mut selected = use_signal(Vec::<String>::new);
        let changed = records.clone();
        let confirmed = records.clone();
        rsx! {
            ConversationPrompt {
                question: Some("Choose options".to_string()),
                actions: Some(rsx! { PromptConfirmation {
                    confirm_label: "Continue".to_string(),
                    enabled: !selected().is_empty(),
                    pending,
                    cancel_label: Some("Cancel".to_string()),
                    on_cancel: move |_| records.borrow_mut().push(("cancel".into(), selected())),
                    on_confirm: move |_| confirmed.borrow_mut().push(("confirm".into(), selected())),
                } }),
                PromptSelection {
                    label: "Choose options".to_string(),
                    mode,
                    numbered: true,
                    disabled: pending,
                    selected: selected(),
                    options: vec![
                        PromptOption { value: "one".into(), label: "One".into(), ..Default::default() },
                        PromptOption { value: "two".into(), label: "Two".into(), ..Default::default() },
                        PromptOption { value: "unavailable".into(), label: "Unavailable".into(), disabled: true, ..Default::default() },
                    ],
                    on_change: move |change: PromptSelectionChange| {
                        let mut current = selected.write();
                        if change.mode == PromptSelectionMode::Single {
                            current.clear();
                            current.push(change.value);
                        } else if let Some(index) =
                            current.iter().position(|value| value == &change.value)
                        {
                            current.remove(index);
                        } else {
                            current.push(change.value);
                        }
                        drop(current);
                        changed.borrow_mut().push(("select".into(), selected()));
                    },
                }
            }
        }
    }

    struct Harness {
        dom: VirtualDom,
        initial: Mutations,
        records: Records,
    }

    impl Harness {
        fn new(mode: PromptSelectionMode, pending: bool) -> Self {
            dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
            let records = Rc::new(RefCell::new(Vec::new()));
            let mut dom = VirtualDom::new_with_props(
                Fixture,
                FixtureProps {
                    mode,
                    pending,
                    records: records.clone(),
                },
            );
            let initial = dom.rebuild_to_vec();
            Self {
                dom,
                initial,
                records,
            }
        }

        fn click(&mut self, label: &str) {
            self.dispatch(
                label,
                "click",
                EventData::Mouse(SerializedMouseData::default()),
            );
            self.dom.render_immediate_to_vec();
        }

        fn number(&mut self, value: &str, modifiers: Modifiers) {
            self.dispatch(
                "Choose options",
                "keydown",
                EventData::Keyboard(SerializedKeyboardData::new(
                    Key::Character(value.to_string()),
                    Code::Digit2,
                    Location::Standard,
                    false,
                    modifiers,
                    false,
                )),
            );
            self.dom.render_immediate_to_vec();
        }

        fn choose(&mut self, label: &str) {
            self.queue_choice(label);
            self.dom.render_immediate_to_vec();
        }

        fn queue_choice(&mut self, label: &str) {
            self.dispatch(
                label,
                "change",
                EventData::Form(SerializedFormData {
                    value: "true".into(),
                    values: Vec::new(),
                    valid: true,
                }),
            );
        }

        fn dispatch(&mut self, label: &str, event: &str, data: EventData) {
            let id = self
                .initial
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "aria-label",
                        value: AttributeValue::Text(value),
                        id,
                        ..
                    } if value == label => Some(*id),
                    _ => None,
                })
                .expect("prompt control");
            self.dom
                .runtime()
                .handle_event(event, Event::new(data.into_any(), true), id);
        }
    }

    #[test]
    fn numbered_choices_select_without_submitting_and_ignore_unavailable_choices() {
        let mut harness = Harness::new(PromptSelectionMode::Single, false);
        harness.number("2", Modifiers::empty());
        harness.number("3", Modifiers::empty());
        harness.number("1", Modifiers::CONTROL);
        assert_eq!(
            *harness.records.borrow(),
            [("select".into(), vec!["two".into()])]
        );
        let mut blocked = Harness::new(PromptSelectionMode::Single, true);
        blocked.number("1", Modifiers::empty());
        assert!(blocked.records.borrow().is_empty());
    }

    #[test]
    fn single_choice_replaces_the_draft_without_confirming_it() {
        let mut harness = Harness::new(PromptSelectionMode::Single, false);
        let html = dioxus_ssr::render(&harness.dom);
        assert!(html.contains("role=\"radiogroup\""));
        assert_eq!(html.matches("type=\"radio\"").count(), 3);
        harness.click("Continue");
        harness.queue_choice("One");
        harness.queue_choice("Two");
        harness.dom.render_immediate_to_vec();
        harness.choose("Unavailable");
        assert_eq!(
            *harness.records.borrow(),
            [
                ("select".into(), vec!["one".into()]),
                ("select".into(), vec!["two".into()])
            ]
        );
        harness.click("Continue");
        assert_eq!(
            harness.records.borrow().last().unwrap(),
            &("confirm".into(), vec!["two".into()])
        );
    }

    #[test]
    fn multiple_choices_toggle_independently_and_cancel_does_not_confirm() {
        let mut harness = Harness::new(PromptSelectionMode::Multiple, false);
        assert_eq!(
            dioxus_ssr::render(&harness.dom)
                .matches("type=\"checkbox\"")
                .count(),
            3
        );
        harness.queue_choice("One");
        harness.queue_choice("Two");
        harness.dom.render_immediate_to_vec();
        harness.choose("One");
        harness.click("Cancel");
        assert_eq!(
            *harness.records.borrow(),
            [
                ("select".into(), vec!["one".into()]),
                ("select".into(), vec!["one".into(), "two".into()]),
                ("select".into(), vec!["two".into()]),
                ("cancel".into(), vec!["two".into()]),
            ]
        );
        let mut pending = Harness::new(PromptSelectionMode::Single, true);
        pending.choose("One");
        pending.click("Continue");
        assert!(pending.records.borrow().is_empty());
        pending.click("Cancel");
        assert_eq!(*pending.records.borrow(), [("cancel".into(), Vec::new())]);
    }
}
