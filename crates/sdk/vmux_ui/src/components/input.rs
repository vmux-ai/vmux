use dioxus::prelude::*;

use crate::cn::cn;
use crate::dom::DomCaret;
use crate::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};
use crate::primitives::Attributes;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum InputSize {
    Sm,
    #[default]
    Md,
    Lg,
}

#[component]
pub fn Input(
    oninput: Option<EventHandler<FormEvent>>,
    onchange: Option<EventHandler<FormEvent>>,
    oninvalid: Option<EventHandler<FormEvent>>,
    onselect: Option<EventHandler<SelectionEvent>>,
    onselectionchange: Option<EventHandler<SelectionEvent>>,
    onfocus: Option<EventHandler<FocusEvent>>,
    onblur: Option<EventHandler<FocusEvent>>,
    onfocusin: Option<EventHandler<FocusEvent>>,
    onfocusout: Option<EventHandler<FocusEvent>>,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    onkeypress: Option<EventHandler<KeyboardEvent>>,
    onkeyup: Option<EventHandler<KeyboardEvent>>,
    oncompositionstart: Option<EventHandler<CompositionEvent>>,
    oncompositionupdate: Option<EventHandler<CompositionEvent>>,
    oncompositionend: Option<EventHandler<CompositionEvent>>,
    oncopy: Option<EventHandler<ClipboardEvent>>,
    oncut: Option<EventHandler<ClipboardEvent>>,
    onpaste: Option<EventHandler<ClipboardEvent>>,
    #[props(default)] size: InputSize,
    #[props(default)] invalid: bool,
    #[props(default)] autofocus: bool,
    #[props(extends = GlobalAttributes)]
    #[props(extends = input)]
    attributes: Vec<Attribute>,
    #[props(default = rsx! {})] children: Element,
) -> Element {
    let size_class = match size {
        InputSize::Sm => "h-7 px-2.5 text-xs",
        InputSize::Md => "h-8 px-3 text-ui",
        InputSize::Lg => "h-9 px-3.5 text-sm",
    };
    let base = cn([
        "relative box-border flex w-full cursor-text items-center rounded-lg border border-control-border bg-control-bg text-foreground shadow-xs transition-[background-color,border-color,box-shadow] duration-150 ease-out placeholder:text-muted-foreground/60 hover:border-control-border-hover hover:bg-control-bg-hover focus:border-control-border-focus focus:bg-control-bg-focus focus:outline-none focus:ring-1 focus:ring-border-strong aria-invalid:border-destructive-border aria-invalid:bg-destructive-subtle aria-invalid:focus:border-destructive aria-invalid:focus:ring-1 aria-invalid:focus:ring-destructive-border disabled:cursor-not-allowed disabled:opacity-45",
        size_class,
    ]);
    let merged = Attributes::from(("class", base)) + attributes;
    rsx! {
        input {
            autofocus: autofocus.then_some("true"),
            aria_invalid: invalid.then_some("true"),
            oninput: move |e| _ = oninput.map(|callback| callback(e)),
            onchange: move |e| _ = onchange.map(|callback| callback(e)),
            oninvalid: move |e| _ = oninvalid.map(|callback| callback(e)),
            onselect: move |e| _ = onselect.map(|callback| callback(e)),
            onselectionchange: move |e| _ = onselectionchange.map(|callback| callback(e)),
            onfocus: move |e| _ = onfocus.map(|callback| callback(e)),
            onblur: move |e| _ = onblur.map(|callback| callback(e)),
            onfocusin: move |e| _ = onfocusin.map(|callback| callback(e)),
            onfocusout: move |e| _ = onfocusout.map(|callback| callback(e)),
            onkeydown: move |e| _ = onkeydown.map(|callback| callback(e)),
            onkeypress: move |e| _ = onkeypress.map(|callback| callback(e)),
            onkeyup: move |e| _ = onkeyup.map(|callback| callback(e)),
            oncompositionstart: move |e| _ = oncompositionstart.map(|callback| callback(e)),
            oncompositionupdate: move |e| _ = oncompositionupdate.map(|callback| callback(e)),
            oncompositionend: move |e| _ = oncompositionend.map(|callback| callback(e)),
            oncopy: move |e| _ = oncopy.map(|callback| callback(e)),
            oncut: move |e| _ = oncut.map(|callback| callback(e)),
            onpaste: move |e| _ = onpaste.map(|callback| callback(e)),
            ..merged,
            {children}
        }
    }
}

#[component]
pub fn InputGroup(
    #[props(default)] size: InputSize,
    #[props(default)] invalid: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    #[props(default = rsx! {})] leading: Element,
    #[props(default = rsx! {})] trailing: Element,
    children: Element,
) -> Element {
    let height = match size {
        InputSize::Sm => "h-7 text-xs",
        InputSize::Md => "h-8 text-ui",
        InputSize::Lg => "h-9 text-sm",
    };
    let border = if invalid {
        "border-destructive-border bg-destructive-subtle focus-within:border-destructive focus-within:ring-1 focus-within:ring-destructive-border"
    } else {
        "border-control-border hover:border-control-border-hover focus-within:border-control-border-focus focus-within:ring-1 focus-within:ring-border-strong"
    };
    let disabled_class = if disabled {
        "cursor-not-allowed opacity-45"
    } else {
        ""
    };
    rsx! {
        div {
            "data-slot": "input-group",
            aria_invalid: invalid.then_some("true"),
            class: cn([
                "flex w-full min-w-0 items-center overflow-hidden rounded-lg border bg-control-bg text-foreground shadow-xs transition-[background-color,border-color,box-shadow] duration-150 ease-out hover:bg-control-bg-hover focus-within:bg-control-bg-focus",
                height,
                border,
                disabled_class,
                class.as_str(),
            ]),
            {leading}
            div { class: "min-w-0 flex-1 [&_input]:h-full [&_input]:w-full [&_input]:border-0 [&_input]:bg-transparent [&_input]:shadow-none [&_input]:ring-0 [&_input]:focus:ring-0",
                {children}
            }
            {trailing}
        }
    }
}

#[component]
pub fn ActionInput(
    value: String,
    placeholder: String,
    aria_label: String,
    action_label: String,
    class: String,
    input_class: String,
    oninput: EventHandler<FormEvent>,
    onkeydown: EventHandler<KeyboardEvent>,
    onblur: EventHandler<FocusEvent>,
    onaction: EventHandler<()>,
    children: Element,
    #[props(default)] autofocus: bool,
    #[props(default)] select_all: bool,
    #[props(default)] selection_key: String,
    #[props(default)] onclick: Option<EventHandler<MouseEvent>>,
    #[props(default)] onfocus: Option<EventHandler<FocusEvent>>,
) -> Element {
    let id = use_hook(|| format!("vmux-action-input-{}", dioxus::core::current_scope_id().0));
    let ime = use_ime_guard();
    let mounted_id = id.clone();
    let action_id = id.clone();
    let selection_id = id.clone();
    let mut observed_selection_key = use_signal(|| selection_key.clone());
    use_effect(use_reactive!(|selection_key| {
        if selection_key == *observed_selection_key.peek() {
            return;
        }
        observed_selection_key.set(selection_key);
        let _ = bool::from(DomCaret(&selection_id));
    }));
    rsx! {
        div {
            class: cn([
                "relative flex min-w-0 items-center",
                class.as_str(),
            ]),
            input {
                id,
                r#type: "text",
                class: cn([
                    "h-full min-w-0 flex-1 bg-transparent outline-none",
                    input_class.as_str(),
                ]),
                value,
                placeholder,
                aria_label,
                autofocus,
                autocomplete: "off",
                onmounted: move |_| {
                    if select_all {
                        let _ = bool::from(DomCaret(&mounted_id));
                    }
                },
                onclick: move |event| {
                    if let Some(handler) = onclick {
                        handler.call(event);
                    }
                },
                onfocus: move |event| {
                    if let Some(handler) = onfocus {
                        handler.call(event);
                    }
                },
                oncompositionstart: move |_| {
                    let _ = ImeComposition::from((ime, true));
                },
                oncompositionend: move |_| {
                    let _ = ImeComposition::from((ime, false));
                },
                oninput: move |event| oninput.call(event),
                onkeydown: move |event| {
                    if ImeKeyHandled::from((ime, &event)).0 {
                        return;
                    }
                    onkeydown.call(event);
                },
                onblur: move |event| onblur.call(event),
            }
            button {
                r#type: "button",
                tabindex: "-1",
                class: "mr-1 flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                title: action_label.clone(),
                aria_label: action_label,
                onpointerdown: move |event| {
                    event.prevent_default();
                    event.stop_propagation();
                },
                onclick: move |event| {
                    event.stop_propagation();
                    onaction.call(());
                    let _ = bool::from(DomCaret(&action_id));
                },
                {children}
            }
        }
    }
}
