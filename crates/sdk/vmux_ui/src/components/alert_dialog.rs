use crate::components::motion::use_presence;
use crate::components::popup::Dismissal;
use crate::focus::FocusTrap;
use crate::primitives::{Attributes, use_controlled_state};
use crate::transport::{HostBinding, HostEffect};
use dioxus::prelude::*;

#[derive(Clone, Copy)]
struct AlertDialogContext {
    open: Memo<bool>,
    set_open: Callback<bool>,
    title_id: Signal<Option<String>>,
    description_id: Signal<Option<String>>,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogRootProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default)]
    pub default_open: bool,
    #[props(default)]
    pub open: ReadSignal<Option<bool>>,
    #[props(default)]
    pub on_open_change: Callback<bool>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogContentProps {
    #[props(default)]
    pub id: ReadSignal<Option<String>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogTitleProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogDescriptionProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogActionsProps {
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogActionProps {
    #[props(default)]
    pub on_click: Option<EventHandler<MouseEvent>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct AlertDialogCancelProps {
    #[props(default)]
    pub on_click: Option<EventHandler<MouseEvent>>,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn AlertDialogRoot(props: AlertDialogRootProps) -> Element {
    let (open, set_open) =
        use_controlled_state(props.open, props.default_open, props.on_open_change);
    Dismissal::use_listener(open(), EventHandler::new(move |()| set_open.call(false)));
    let title_id = use_signal(|| None::<String>);
    let description_id = use_signal(|| None::<String>);
    use_context_provider(|| AlertDialogContext {
        open,
        set_open,
        title_id,
        description_id,
    });
    let presence = use_presence(open(), 150);
    if !presence.mounted {
        return rsx! {};
    }
    let merged = Attributes::new()
        .class("group fixed inset-0 z-[1000] bg-scrim backdrop-blur-[3px] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[dx-fade-zoom-out_150ms_ease-in_forwards] data-[state=open]:animate-[dx-fade-zoom-in_180ms_var(--ease-out)_forwards] motion-reduce:animate-none")
        .merge(props.attributes);
    rsx! {
        div {
            id: (props.id)(),
            "data-state": presence.state,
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
pub fn AlertDialogContent(props: AlertDialogContentProps) -> Element {
    let context: AlertDialogContext = use_context();
    let fallback_id =
        use_hook(|| format!("vmux-alert-dialog-{}", dioxus::core::current_scope_id().0));
    let resolved_id = (props.id)().unwrap_or(fallback_id);
    let drop_id = resolved_id.clone();
    let mount_id = resolved_id.clone();
    use_drop(move || {
        let trap = FocusTrap {
            element_id: drop_id,
        };
        HostBinding::emit_effect(HostEffect::from((&trap, false)));
    });
    let state = if (context.open)() { "open" } else { "closed" };
    let merged = Attributes::new()
        .class("fixed left-1/2 top-1/2 z-[1001] flex w-full max-w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-xl border border-border bg-popover px-6 py-5 text-center font-sans text-foreground shadow-[var(--shadow-modal)] focus:outline-none sm:max-w-lg sm:text-left")
        .merge(props.attributes);
    rsx! {
        div {
            id: resolved_id,
            role: "alertdialog",
            tabindex: "-1",
            aria_modal: true,
            aria_labelledby: (context.title_id)(),
            aria_describedby: (context.description_id)(),
            "data-state": state,
            onmounted: move |_| {
                let trap = FocusTrap {
                    element_id: mount_id.clone(),
                };
                HostBinding::emit_effect(HostEffect::from((&trap, true)));
                #[cfg(target_arch = "wasm32")]
                HostBinding::emit_effect(HostEffect::Focus {
                    element: mount_id.clone(),
                });
            },
            onclick: move |event| event.stop_propagation(),
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn AlertDialogTitle(props: AlertDialogTitleProps) -> Element {
    let mut context: AlertDialogContext = use_context();
    let id = use_hook(|| format!("vmux-alert-title-{}", dioxus::core::current_scope_id().0));
    let id_for_effect = id.clone();
    use_effect(move || {
        context.title_id.set(Some(id_for_effect.clone()));
    });
    let merged = Attributes::new()
        .class("m-0 text-base font-semibold tracking-[-0.015em] text-foreground")
        .merge(props.attributes);
    rsx! {
        h2 {
            id,
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn AlertDialogDescription(props: AlertDialogDescriptionProps) -> Element {
    let mut context: AlertDialogContext = use_context();
    let id = use_hook(|| format!("vmux-alert-desc-{}", dioxus::core::current_scope_id().0));
    let id_for_effect = id.clone();
    use_effect(move || {
        context.description_id.set(Some(id_for_effect.clone()));
    });
    let merged = Attributes::new()
        .class("m-0 text-sm leading-relaxed text-muted-foreground")
        .merge(props.attributes);
    rsx! {
        p {
            id,
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn AlertDialogActions(props: AlertDialogActionsProps) -> Element {
    let merged = Attributes::new()
        .class("flex flex-col-reverse gap-3 sm:flex-row sm:justify-end")
        .merge(props.attributes);
    rsx! {
        div {
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn AlertDialogCancel(props: AlertDialogCancelProps) -> Element {
    let context: AlertDialogContext = use_context();
    let merged = Attributes::new()
        .class("cursor-pointer rounded-md border border-border bg-card px-3.5 py-1.5 text-ui font-medium text-foreground shadow-xs transition-[background-color,border-color,transform] duration-150 hover:border-control-border-hover hover:bg-surface-subtle active:scale-[0.97] focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 focus-visible:ring-offset-2 focus-visible:ring-offset-popover motion-reduce:transition-none")
        .merge(props.attributes);
    rsx! {
        button {
            r#type: "button",
            onclick: move |event| {
                if let Some(handler) = props.on_click {
                    handler.call(event);
                }
                context.set_open.call(false);
            },
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn AlertDialogAction(props: AlertDialogActionProps) -> Element {
    let context: AlertDialogContext = use_context();
    let merged = Attributes::new()
        .class("cursor-pointer rounded-md border border-destructive bg-destructive px-3.5 py-1.5 text-ui font-medium text-destructive-foreground shadow-xs transition-[opacity,transform] duration-150 hover:opacity-90 active:scale-[0.97] focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 focus-visible:ring-offset-2 focus-visible:ring-offset-popover motion-reduce:transition-none")
        .merge(props.attributes);
    rsx! {
        button {
            r#type: "button",
            onclick: move |event| {
                if let Some(handler) = props.on_click {
                    handler.call(event);
                }
                context.set_open.call(false);
            },
            ..merged,
            {props.children}
        }
    }
}
