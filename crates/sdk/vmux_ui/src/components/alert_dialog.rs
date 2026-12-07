use crate::components::popup::Dismissal;
use crate::primitives::Attributes;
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
        Dismissal::use_open(props.open, props.default_open, props.on_open_change);
    let title_id = use_signal(|| None::<String>);
    let description_id = use_signal(|| None::<String>);
    use_context_provider(|| AlertDialogContext {
        open,
        set_open,
        title_id,
        description_id,
    });
    if !open() {
        return rsx! {};
    }
    let merged = Attributes::new()
        .class("group fixed inset-0 z-[1000] bg-scrim data-[state=closed]:animate-[dx-fade-zoom-out_150ms_ease-in_forwards] data-[state=open]:animate-[dx-fade-zoom-in_150ms_ease-out_forwards]")
        .merge(props.attributes);
    rsx! {
        div {
            id: (props.id)(),
            "data-state": "open",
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
        .class("fixed left-1/2 top-1/2 z-[1001] flex w-full max-w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-lg border border-border bg-background px-6 pb-6 pt-8 text-center font-sans text-foreground shadow-[0_2px_10px_rgb(0_0_0_/_18%)] sm:max-w-lg sm:text-left")
        .merge(props.attributes);
    rsx! {
        div {
            id: resolved_id,
            role: "alertdialog",
            tabindex: "-1",
            aria_modal: true,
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
pub fn AlertDialogTitle(props: AlertDialogTitleProps) -> Element {
    let mut context: AlertDialogContext = use_context();
    let id = use_hook(|| format!("vmux-alert-title-{}", dioxus::core::current_scope_id().0));
    let id_for_effect = id.clone();
    use_effect(move || {
        context.title_id.set(Some(id_for_effect.clone()));
    });
    let merged = Attributes::new()
        .class("m-0 text-xl font-bold text-foreground")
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
        .class("m-0 text-base text-muted-foreground")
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
        .class("cursor-pointer rounded-md border border-border bg-background px-[18px] py-2 text-base text-muted-foreground transition-colors hover:bg-accent dark:bg-card")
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
        .class("cursor-pointer rounded-md border border-destructive bg-destructive px-[18px] py-2 text-base text-destructive-foreground transition-colors hover:opacity-90 focus-visible:shadow-[0_0_0_2px_var(--ring)]")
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
