use crate::cn::cn;
use crate::components::meter::{Spinner, SpinnerSize};
use crate::components::tooltip::Tooltip;
use crate::icon::{LineIcon, LineIconView};
use crate::primitives::Attributes;
#[cfg(feature = "tui")]
use crate::primitives::Pressable;
#[cfg(feature = "tui")]
use crate::surface::{Renderer, SemanticTone, SurfaceInsets, SurfaceRole, use_renderer};
#[cfg(feature = "tui")]
use dioxus::core::AttributeValue;
use dioxus::prelude::*;

const BUTTON_BASE: &str = "cursor-pointer select-none inline-flex items-center justify-center rounded-md font-medium tracking-[-0.005em] transition-[background-color,border-color,color,box-shadow,transform,opacity] duration-150 ease-out active:scale-[0.97] disabled:active:scale-100 motion-reduce:transition-none motion-reduce:active:scale-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-45";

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
                "bg-surface-hover text-foreground hover:bg-surface-active active:bg-surface-selected"
            }
            ButtonVariant::Destructive => {
                "bg-destructive text-destructive-foreground shadow-[0_1px_2px_rgba(0,0,0,0.08),inset_0_1px_0_rgba(255,255,255,0.14)] hover:bg-destructive/90"
            }
            ButtonVariant::Outline => {
                "border border-border bg-card text-foreground shadow-xs hover:border-control-border-hover hover:bg-surface-subtle"
            }
            ButtonVariant::Ghost => {
                "text-muted-foreground hover:bg-surface-hover hover:text-foreground"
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
    #[props(default)] loading: bool,
    #[props(default)] active: bool,
    #[props(extends=GlobalAttributes)]
    #[props(extends=button)]
    attributes: Vec<Attribute>,
    #[props(default)] on_press: Option<EventHandler<()>>,
    onclick: Option<EventHandler<MouseEvent>>,
    onmousedown: Option<EventHandler<MouseEvent>>,
    onmouseup: Option<EventHandler<MouseEvent>>,
    children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let id = attributes.iter().find_map(|attr| {
            if attr.name == "id"
                && let AttributeValue::Text(value) = &attr.value
            {
                Some(value.clone())
            } else {
                None
            }
        });
        let disabled = loading
            || attributes.iter().any(|attr| {
                attr.name == "disabled"
                    && matches!(
                        attr.value,
                        AttributeValue::Bool(true) | AttributeValue::Text(_)
                    )
            });
        let tone = match variant {
            ButtonVariant::Primary => SemanticTone::Primary,
            ButtonVariant::Destructive => SemanticTone::Destructive,
            ButtonVariant::Outline => SemanticTone::Accent,
            ButtonVariant::Ghost => SemanticTone::Muted,
            ButtonVariant::Secondary => SemanticTone::Default,
        };
        return rsx! {
            Pressable {
                id,
                padding: SurfaceInsets::from((1, 0)),
                role: SurfaceRole::Button,
                tone,
                disabled,
                active,
                on_press,
                {children}
            }
        };
    }
    let busy_class = if loading {
        "pointer-events-none opacity-75"
    } else {
        ""
    };
    let active_class = if active { "ring-2 ring-ring" } else { "" };
    let class = cn([
        BUTTON_BASE,
        size.classes(),
        variant.classes(),
        active_class,
        busy_class,
    ]);
    let has_type = attributes.iter().any(|attr| attr.name == "type");
    let merged = Attributes::new().class(class).merge(attributes);

    rsx! {
        button {
            r#type: (!has_type).then_some("button"),
            aria_busy: loading.then_some("true"),
            "data-active": active.then_some("true"),
            onclick: move |event| {
                if !loading {
                    if let Some(handler) = &on_press {
                        event.stop_propagation();
                        handler.call(());
                    }
                    if let Some(f) = &onclick {
                        f.call(event);
                    }
                }
            },
            onmousedown: move |event| {
                if !loading && let Some(f) = &onmousedown {
                    f.call(event);
                }
            },
            onmouseup: move |event| {
                if !loading && let Some(f) = &onmouseup {
                    f.call(event);
                }
            },
            ..merged,
            if loading {
                Spinner { size: SpinnerSize::Xs }
            }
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
        "text-muted-foreground hover:bg-destructive-subtle hover:text-destructive"
    } else if active {
        "bg-surface-hover text-foreground"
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
