use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::components::popup::Dismissal;
use crate::i18n::translate;
use crate::ime::use_ime_guard;
use crate::primitives::Attributes;
use dioxus::prelude::*;

const DIALOG_ROOT: &str = "group fixed inset-0 z-[1000] bg-scrim opacity-0 will-change-[opacity,transform] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[dx-fade-zoom-out_150ms_ease-in_forwards] data-[state=open]:animate-[dx-fade-zoom-in_150ms_ease-out_forwards]";

const DIALOG_PANEL: &str = "fixed left-1/2 top-1/2 z-[1001] flex w-full max-w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-lg border border-border bg-background px-6 pb-6 pt-8 text-center font-sans text-muted-foreground shadow-[0_2px_10px_rgb(0_0_0_/_18%)] sm:max-w-lg sm:text-left";

const DIALOG_TITLE: &str = "m-0 text-xl font-bold text-muted-foreground";

const DIALOG_DESC: &str = "m-0 text-base text-muted-foreground";

#[derive(Clone, Copy)]
struct DialogContext {
    open: Memo<bool>,
    is_modal: ReadSignal<bool>,
    title_id: Signal<Option<String>>,
    description_id: Signal<Option<String>>,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogRootProps {
    pub id: ReadSignal<Option<String>>,
    #[props(default = ReadSignal::new(Signal::new(true)))]
    pub is_modal: ReadSignal<bool>,
    pub open: ReadSignal<Option<bool>>,
    #[props(default)]
    pub default_open: bool,
    #[props(default)]
    pub on_open_change: Callback<bool>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogContentProps {
    pub id: ReadSignal<Option<String>>,
    #[props(default)]
    pub class: Option<String>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogTitleProps {
    pub id: ReadSignal<Option<String>>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogDescriptionProps {
    pub id: ReadSignal<Option<String>>,
    #[props(extends = GlobalAttributes)]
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
    use_drop(move || {
        crate::transport::Host::run_script(
            "if(globalThis.__vmuxDialogPrevFocus instanceof HTMLElement){globalThis.__vmuxDialogPrevFocus.focus();globalThis.__vmuxDialogPrevFocus=null;}".to_string(),
        );
    });
    if !(context.open)() {
        return rsx! {};
    }
    let class = cn([DIALOG_PANEL, props.class.as_deref().unwrap_or_default()]);
    let merged = Attributes::new().class(class).merge(props.attributes);
    rsx! {
        div {
            id: (props.id)(),
            role: "dialog",
            tabindex: "-1",
            aria_modal: (context.is_modal)(),
            aria_labelledby: (context.title_id)(),
            aria_describedby: (context.description_id)(),
            "data-state": "open",
            onmounted: move |event| {
                crate::transport::Host::run_script(
                    "if(document.activeElement instanceof HTMLElement){globalThis.__vmuxDialogPrevFocus=document.activeElement;}".to_string(),
                );
                let element = event.data();
                spawn(async move {
                    let _ = element.set_focus(true).await;
                });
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModalAnchor {
    #[default]
    Center,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModalPosition {
    Viewport { anchor: ModalAnchor, inset: f32 },
    At { x: f32, y: f32 },
}

impl Default for ModalPosition {
    fn default() -> Self {
        Self::Viewport {
            anchor: ModalAnchor::Center,
            inset: 16.0,
        }
    }
}

#[component]
pub fn PositionedModal(
    open: bool,
    #[props(default)] position: ModalPosition,
    #[props(default = true)] blocking: bool,
    #[props(default = true)] dismiss_on_outside: bool,
    #[props(default = 1000)] layer: u32,
    #[props(default)] width: Option<f32>,
    #[props(default)] height: Option<f32>,
    #[props(default)] class: String,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    if !open {
        return rsx! {};
    }
    let container_class = if blocking {
        "fixed inset-0 bg-scrim"
    } else {
        "pointer-events-none fixed inset-0"
    };
    let container_style = format!("z-index: {layer};");
    let panel_class = cn([
        "pointer-events-auto fixed flex flex-col gap-3 rounded-lg border border-border bg-background p-4 font-sans text-foreground shadow-[0_4px_24px_rgb(0_0_0_/_24%)]",
        class.as_str(),
    ]);
    let mut panel_style = match position {
        ModalPosition::Viewport { anchor, inset } => match anchor {
            ModalAnchor::Center => {
                "left: 50%; top: 50%; transform: translate(-50%, -50%);".to_string()
            }
            ModalAnchor::Top => {
                format!("left: 50%; top: {inset}px; transform: translateX(-50%);")
            }
            ModalAnchor::Bottom => {
                format!("left: 50%; bottom: {inset}px; transform: translateX(-50%);")
            }
            ModalAnchor::Left => {
                format!("left: {inset}px; top: 50%; transform: translateY(-50%);")
            }
            ModalAnchor::Right => {
                format!("right: {inset}px; top: 50%; transform: translateY(-50%);")
            }
            ModalAnchor::TopLeft => format!("left: {inset}px; top: {inset}px;"),
            ModalAnchor::TopRight => format!("right: {inset}px; top: {inset}px;"),
            ModalAnchor::BottomLeft => format!("left: {inset}px; bottom: {inset}px;"),
            ModalAnchor::BottomRight => format!("right: {inset}px; bottom: {inset}px;"),
        },
        ModalPosition::At { x, y } => format!("left: {x}px; top: {y}px;"),
    };
    panel_style.push_str(&format!(" z-index: {};", layer.saturating_add(1)));
    if let Some(width) = width {
        panel_style.push_str(&format!(" width: {width}px;"));
    }
    if let Some(height) = height {
        panel_style.push_str(&format!(" height: {height}px;"));
    }
    rsx! {
        div {
            class: container_class,
            style: "{container_style}",
            onclick: move |_| {
                if dismiss_on_outside
                    && let Some(handler) = &on_dismiss
                {
                    handler.call(());
                }
            },
            div {
                role: "dialog",
                aria_modal: blocking,
                class: panel_class,
                style: "{panel_style}",
                onclick: move |event| event.stop_propagation(),
                {children}
            }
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
            attributes: vec![],
            DialogContent { class: content_class, attributes: vec![],
                DialogTitle { attributes: vec![], "{title}" }
                input {
                    class: "w-full rounded-md border border-border bg-foreground/[0.04] px-3 py-2 text-sm text-foreground outline-none transition-colors focus:border-primary/50",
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
            attributes: vec![],
            DialogContent { class: content_class, attributes: vec![],
                DialogTitle { attributes: vec![], "{title}" }
                if !description.is_empty() {
                    DialogDescription { class: description_class, attributes: vec![], "{description}" }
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
