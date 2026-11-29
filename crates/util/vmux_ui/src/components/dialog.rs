use crate::cn::cn;
use crate::components::popup::Dismissal;
use dioxus::prelude::*;
use dioxus_primitives::dialog::{
    self, DialogContentProps, DialogDescriptionProps, DialogRootProps, DialogTitleProps,
};

const DIALOG_ROOT: &str = "group fixed inset-0 z-[1000] bg-scrim opacity-0 will-change-[opacity,transform] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[dx-fade-zoom-out_150ms_ease-in_forwards] data-[state=open]:animate-[dx-fade-zoom-in_150ms_ease-out_forwards]";

const DIALOG_PANEL: &str = "fixed left-1/2 top-1/2 z-[1001] flex w-full max-w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-lg border border-border bg-background px-6 pb-6 pt-8 text-center font-sans text-muted-foreground shadow-[0_2px_10px_rgb(0_0_0_/_18%)] sm:max-w-lg sm:text-left";

const DIALOG_TITLE: &str = "m-0 text-xl font-bold text-muted-foreground";

const DIALOG_DESC: &str = "m-0 text-base text-muted-foreground";

#[component]
pub fn DialogRoot(props: DialogRootProps) -> Element {
    let (open, on_open_change) =
        Dismissal::use_open(props.open, props.default_open, props.on_open_change);
    let controlled = use_memo(move || Some(open()));
    rsx! {
        dialog::DialogRoot {
            class: DIALOG_ROOT,
            id: props.id,
            is_modal: props.is_modal,
            open: controlled,
            default_open: props.default_open,
            on_open_change,
            attributes: props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn DialogContent(props: DialogContentProps) -> Element {
    let class = cn([DIALOG_PANEL, props.class.as_deref().unwrap_or_default()]);
    rsx! {
        dialog::DialogContent { class: Some(class), id: props.id, attributes: props.attributes, {props.children} }
    }
}

#[component]
pub fn DialogTitle(props: DialogTitleProps) -> Element {
    rsx! {
        dialog::DialogTitle {
            class: DIALOG_TITLE,
            id: props.id,
            attributes: props.attributes,
            {props.children}
        }
    }
}

#[component]
pub fn DialogDescription(props: DialogDescriptionProps) -> Element {
    rsx! {
        dialog::DialogDescription {
            class: DIALOG_DESC,
            id: props.id,
            attributes: props.attributes,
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
