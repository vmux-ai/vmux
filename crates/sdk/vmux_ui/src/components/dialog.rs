use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::components::input::Input;
use crate::components::popup::Dismissal;
use crate::i18n::translate;
use crate::ime::use_ime_guard;
use crate::primitives::Attributes;
use dioxus::prelude::*;

const DIALOG_ROOT: &str = "group fixed inset-0 z-[1000] bg-scrim backdrop-blur-[3px] opacity-0 will-change-[opacity,transform] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[dx-fade-zoom-out_150ms_ease-in_forwards] data-[state=open]:animate-[dx-fade-zoom-in_180ms_cubic-bezier(0.22,1,0.36,1)_forwards]";

const DIALOG_PANEL: &str = "fixed left-1/2 top-1/2 z-[1001] flex w-full max-w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-xl border border-border bg-popover px-6 py-5 text-center font-sans text-foreground shadow-[var(--shadow-modal)] sm:max-w-lg sm:text-left";

const DIALOG_TITLE: &str = "m-0 text-base font-semibold tracking-[-0.015em] text-foreground";

const DIALOG_DESC: &str = "m-0 text-sm leading-relaxed text-muted-foreground";

#[derive(Clone, Copy)]
struct DialogContext {
    open: Memo<bool>,
    is_modal: ReadSignal<bool>,
    title_id: Signal<Option<String>>,
    description_id: Signal<Option<String>>,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogRootProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default = ReadSignal::new(Signal::new(true)))]
    pub is_modal: ReadSignal<bool>,
    #[props(default)]
    pub open: ReadSignal<Option<bool>>,
    #[props(default)]
    pub default_open: bool,
    #[props(default)]
    pub on_open_change: Callback<bool>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogContentProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogTitleProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogDescriptionProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn DialogRoot(props: DialogRootProps) -> Element {
    let (open, set_open) =
        Dismissal::use_open(props.open, props.default_open, props.on_open_change);
    let title_id = use_signal(|| None::<String>);
    let description_id = use_signal(|| None::<String>);
    use_context_provider(|| DialogContext {
        open,
        is_modal: props.is_modal,
        title_id,
        description_id,
    });
    if !open() {
        return rsx! {};
    }
    let merged = Attributes::new().class(DIALOG_ROOT).merge(props.attributes);
    rsx! {
        div {
            id: (props.id)(),
            "data-state": "open",
            onclick: move |_| set_open.call(false),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    event.prevent_default();
                    set_open.call(false);
                }
            },
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn DialogContent(props: DialogContentProps) -> Element {
    let context: DialogContext = use_context();
    let fallback_id = use_hook(|| format!("vmux-dialog-{}", dioxus::core::current_scope_id().0));
    use_drop(move || {
        crate::transport::Host::run_script(
            "if(Array.isArray(globalThis.__vmuxFocusStack)){const el=globalThis.__vmuxFocusStack.pop();if(el instanceof HTMLElement&&el.isConnected){el.focus();}}".to_string(),
        );
    });
    if !(context.open)() {
        return rsx! {};
    }
    let resolved_id = (props.id)().unwrap_or(fallback_id);
    let mount_id = resolved_id.clone();
    let merged = Attributes::new()
        .class(DIALOG_PANEL)
        .merge(props.attributes);
    rsx! {
        div {
            id: resolved_id,
            role: "dialog",
            tabindex: "-1",
            aria_modal: (context.is_modal)(),
            aria_labelledby: (context.title_id)(),
            aria_describedby: (context.description_id)(),
            "data-state": "open",
            onmounted: move |_| {
                let id_json = serde_json::to_string(&mount_id).unwrap_or_default();
                crate::transport::Host::run_script(format!(
                    "(globalThis.__vmuxFocusStack??=[]).push(document.activeElement instanceof HTMLElement?document.activeElement:null);const d=document.getElementById({id_json});if(d instanceof HTMLElement&&!d.contains(document.activeElement)){{d.focus();}}"
                ));
            },
            onclick: move |event| event.stop_propagation(),
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn DialogTitle(props: DialogTitleProps) -> Element {
    let mut context: DialogContext = use_context();
    let fallback_id =
        use_hook(|| format!("vmux-dialog-title-{}", dioxus::core::current_scope_id().0));
    let resolved_id = (props.id)().unwrap_or(fallback_id);
    let id_for_effect = resolved_id.clone();
    use_effect(move || {
        context.title_id.set(Some(id_for_effect.clone()));
    });
    let merged = Attributes::new()
        .class(DIALOG_TITLE)
        .merge(props.attributes);
    rsx! {
        h2 {
            id: resolved_id,
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn DialogDescription(props: DialogDescriptionProps) -> Element {
    let mut context: DialogContext = use_context();
    let fallback_id =
        use_hook(|| format!("vmux-dialog-desc-{}", dioxus::core::current_scope_id().0));
    let resolved_id = (props.id)().unwrap_or(fallback_id);
    let id_for_effect = resolved_id.clone();
    use_effect(move || {
        context.description_id.set(Some(id_for_effect.clone()));
    });
    let merged = Attributes::new().class(DIALOG_DESC).merge(props.attributes);
    rsx! {
        p {
            id: resolved_id,
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn PromptDialog(
    open: bool,
    title: String,
    value: String,
    #[props(default)] placeholder: String,
    #[props(default)] submit_label: String,
    #[props(default)] cancel_label: String,
    #[props(default)] submit_disabled: bool,
    #[props(default = "max-w-[360px] p-4".to_string())] content_class: String,
    on_input: EventHandler<String>,
    on_submit: EventHandler<()>,
    on_dismiss: EventHandler<()>,
) -> Element {
    let ime = use_ime_guard();
    if !open {
        return rsx! {};
    }
    let cancel_text = if cancel_label.is_empty() {
        translate("common-cancel")
    } else {
        cancel_label
    };
    let submit_text = if submit_label.is_empty() {
        translate("common-save")
    } else {
        submit_label
    };
    rsx! {
        DialogRoot {
            open: true,
            on_open_change: Callback::new(move |next: bool| {
                if !next {
                    on_dismiss.call(());
                }
            }),
            DialogContent { class: content_class,
                DialogTitle { "{title}" }
                Input {
                    autofocus: true,
                    value: "{value}",
                    placeholder: "{placeholder}",
                    oninput: move |event: FormEvent| on_input.call(event.value()),
                    oncompositionstart: move |_| ime.start(),
                    oncompositionend: move |_| ime.commit(),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if ime.swallows(&event) {
                            return;
                        }
                        if event.key() == Key::Enter {
                            if !submit_disabled {
                                event.prevent_default();
                                on_submit.call(());
                            }
                        } else if event.key() == Key::Escape {
                            event.prevent_default();
                            on_dismiss.call(());
                        }
                    },
                }
                div { class: "flex justify-end gap-2",
                    Button {
                        size: ButtonSize::Xs,
                        variant: ButtonVariant::Ghost,
                        onclick: move |_| on_dismiss.call(()),
                        "{cancel_text}"
                    }
                    Button {
                        size: ButtonSize::Xs,
                        variant: ButtonVariant::Primary,
                        disabled: submit_disabled,
                        onclick: move |_| on_submit.call(()),
                        "{submit_text}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ConfirmDialog(
    open: bool,
    title: String,
    #[props(default)] description: String,
    #[props(default)] description_class: String,
    #[props(default)] confirm_label: String,
    #[props(default)] cancel_label: String,
    #[props(default = true)] destructive: bool,
    #[props(default = ButtonSize::Xs)] button_size: ButtonSize,
    #[props(default = ButtonVariant::Ghost)] cancel_variant: ButtonVariant,
    #[props(default = "max-w-[360px] p-4".to_string())] content_class: String,
    #[props(default = rsx! {})] children: Element,
    on_confirm: EventHandler<()>,
    on_dismiss: EventHandler<()>,
) -> Element {
    if !open {
        return rsx! {};
    }
    let cancel_text = if cancel_label.is_empty() {
        translate("common-cancel")
    } else {
        cancel_label
    };
    let confirm_text = if confirm_label.is_empty() {
        translate("common-delete")
    } else {
        confirm_label
    };
    let confirm_variant = if destructive {
        ButtonVariant::Destructive
    } else {
        ButtonVariant::Primary
    };
    rsx! {
        DialogRoot {
            open: true,
            on_open_change: Callback::new(move |next: bool| {
                if !next {
                    on_dismiss.call(());
                }
            }),
            DialogContent { class: content_class,
                DialogTitle { "{title}" }
                if !description.is_empty() {
                    DialogDescription { class: description_class, "{description}" }
                }
                {children}
                div { class: "flex justify-end gap-2",
                    Button {
                        size: button_size,
                        variant: cancel_variant,
                        onclick: move |_| on_dismiss.call(()),
                        "{cancel_text}"
                    }
                    Button {
                        size: button_size,
                        variant: confirm_variant,
                        onclick: move |_| on_confirm.call(()),
                        "{confirm_text}"
                    }
                }
            }
        }
    }
}
