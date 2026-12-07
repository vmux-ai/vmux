use crate::cn::cn;
use crate::components::tooltip::Tooltip;
use crate::icon::{LineIcon, LineIconView};
use crate::primitives::Attributes;
use dioxus::prelude::*;

const BUTTON_BASE: &str = "cursor-pointer inline-flex items-center justify-center rounded-lg font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-50";

#[derive(Copy, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Destructive,
    Outline,
    Ghost,
}

impl ButtonVariant {
    pub fn classes(&self) -> &'static str {
        match self {
            ButtonVariant::Primary => "vmux-primary-action",
            ButtonVariant::Secondary => {
                "border border-border bg-card text-foreground/90 shadow-[0_1px_1px_rgba(0,0,0,0.03)] hover:bg-foreground/[0.04]"
            }
            ButtonVariant::Destructive => {
                "bg-destructive text-destructive-foreground hover:bg-destructive/90"
            }
            ButtonVariant::Outline => {
                "border border-input bg-background text-foreground hover:bg-accent hover:text-accent-foreground"
            }
            ButtonVariant::Ghost => {
                "text-muted-foreground hover:bg-accent hover:text-accent-foreground"
            }
        }
    }
}

#[derive(Copy, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum ButtonSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Icon,
    Block,
}

impl ButtonSize {
    pub fn classes(&self) -> &'static str {
        match self {
            ButtonSize::Xs => "h-6 gap-1 px-2 text-ui-xs",
            ButtonSize::Sm => "h-7 gap-1.5 px-2.5 text-ui-sm",
            ButtonSize::Md => "h-8 gap-2 px-3.5 text-ui",
            ButtonSize::Lg => "h-9 gap-2 px-4 text-sm",
            ButtonSize::Icon => "h-7 w-7 shrink-0",
            ButtonSize::Block => "w-full justify-start gap-2 px-3 py-1.5 text-left text-ui",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum IconButtonSize {
    Xs,
    #[default]
    Sm,
    Md,
}

impl IconButtonSize {
    fn box_class(self) -> &'static str {
        match self {
            Self::Xs => "size-6",
            Self::Sm => "size-7",
            Self::Md => "size-8",
        }
    }

    fn icon_class(self) -> &'static str {
        match self {
            Self::Xs | Self::Sm => "size-3.5",
            Self::Md => "size-4",
        }
    }
}

#[component]
pub fn Button(
    #[props(default)] variant: ButtonVariant,
    #[props(default)] size: ButtonSize,
    #[props(extends=GlobalAttributes)]
    #[props(extends=button)]
    attributes: Vec<Attribute>,
    onclick: Option<EventHandler<MouseEvent>>,
    onmousedown: Option<EventHandler<MouseEvent>>,
    onmouseup: Option<EventHandler<MouseEvent>>,
    children: Element,
) -> Element {
    let class = cn([BUTTON_BASE, size.classes(), variant.classes()]);
    let has_type = attributes.iter().any(|attr| attr.name == "type");
    let merged = Attributes::new().class(class).merge(attributes);

    rsx! {
        button {
            r#type: (!has_type).then_some("button"),
            onclick: move |event| {
                if let Some(f) = &onclick {
                    f.call(event);
                }
            },
            onmousedown: move |event| {
                if let Some(f) = &onmousedown {
                    f.call(event);
                }
            },
            onmouseup: move |event| {
                if let Some(f) = &onmouseup {
                    f.call(event);
                }
            },
            ..merged,
            {children}
        }
    }
}

#[component]
pub fn IconButton(
    label: String,
    icon: LineIcon,
    #[props(default = ButtonVariant::Ghost)] variant: ButtonVariant,
    #[props(default)] size: IconButtonSize,
    #[props(default)] active: bool,
    #[props(default)] subtle: bool,
    #[props(default)] destructive: bool,
    #[props(default)] tooltip: Option<String>,
    #[props(extends=GlobalAttributes)]
    #[props(extends=button)]
    attributes: Vec<Attribute>,
    onclick: Option<EventHandler<MouseEvent>>,
    onmousedown: Option<EventHandler<MouseEvent>>,
    onmouseup: Option<EventHandler<MouseEvent>>,
) -> Element {
    let tone = if destructive {
        "text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
    } else if active {
        "bg-foreground/[0.08] text-foreground"
    } else {
        ""
    };
    let visibility = if subtle && !active {
        "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100"
    } else {
        ""
    };
    let merged = Attributes::new()
        .class(cn([size.box_class(), tone, visibility]))
        .merge(attributes);
    let button = rsx! {
        Button {
            variant,
            size: ButtonSize::Icon,
            aria_label: "{label}",
            aria_pressed: active.then_some("true"),
            onclick,
            onmousedown,
            onmouseup,
            attributes: merged,
            LineIconView { icon, class: size.icon_class().to_string() }
        }
    };
    if let Some(tip) = tooltip {
        rsx! { Tooltip { label: tip, {button} } }
    } else {
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn ButtonProbe() -> Element {
        rsx! {
            Button { "Cancel" }
            Button { r#type: "submit", "Save" }
        }
    }

    #[test]
    fn button_defaults_to_type_button_and_allows_submit_override() {
        let mut dom = VirtualDom::new(ButtonProbe);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("type=\"button\""), "html: {html}");
        assert!(html.contains("type=\"submit\""), "html: {html}");
    }
}
