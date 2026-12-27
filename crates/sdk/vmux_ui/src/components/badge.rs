use crate::cn::cn;
use crate::primitives::Attributes;
#[cfg(feature = "tui")]
use crate::primitives::{Row, Text};
#[cfg(feature = "tui")]
use crate::surface::{Renderer, SemanticTone, SurfaceInsets, SurfaceRole, use_renderer};
#[cfg(feature = "tui")]
use dioxus::core::AttributeValue;
use dioxus::prelude::*;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BadgeTone {
    #[default]
    Neutral,
    Primary,
    Success,
    Warning,
    Destructive,
    Info,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BadgeVariant {
    #[default]
    Soft,
    Outline,
    Solid,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BadgeSize {
    Xs,
    #[default]
    Sm,
    Md,
}

impl BadgeSize {
    fn class(self) -> &'static str {
        match self {
            Self::Xs => "px-1.5 py-0.5 text-ui-xxs",
            Self::Sm => "px-2 py-0.5 text-ui-xs",
            Self::Md => "px-2.5 py-1 text-ui-sm",
        }
    }
}

impl BadgeTone {
    fn style(self, variant: BadgeVariant) -> &'static str {
        match (self, variant) {
            (Self::Neutral, BadgeVariant::Soft) => {
                "bg-surface-subtle text-muted-foreground ring-1 ring-inset ring-border"
            }
            (Self::Primary, BadgeVariant::Soft) => {
                "bg-surface-hover text-foreground ring-1 ring-inset ring-border"
            }
            (Self::Success, BadgeVariant::Soft) => {
                "bg-success-subtle text-success ring-1 ring-inset ring-success-border"
            }
            (Self::Warning, BadgeVariant::Soft) => {
                "bg-warning-subtle text-warning ring-1 ring-inset ring-warning-border"
            }
            (Self::Destructive, BadgeVariant::Soft) => {
                "bg-destructive-subtle text-destructive ring-1 ring-inset ring-destructive-border"
            }
            (Self::Info, BadgeVariant::Soft) => {
                "bg-info-subtle text-info ring-1 ring-inset ring-info-border"
            }
            (Self::Neutral, BadgeVariant::Outline) => "border border-border text-muted-foreground",
            (Self::Primary, BadgeVariant::Outline) => "border border-border-strong text-foreground",
            (Self::Success, BadgeVariant::Outline) => "border border-success-border text-success",
            (Self::Warning, BadgeVariant::Outline) => "border border-warning-border text-warning",
            (Self::Destructive, BadgeVariant::Outline) => {
                "border border-destructive-border text-destructive"
            }
            (Self::Info, BadgeVariant::Outline) => "border border-info-border text-info",
            (Self::Neutral, BadgeVariant::Solid) => "bg-secondary text-secondary-foreground",
            (Self::Primary, BadgeVariant::Solid) => "bg-primary text-primary-foreground",
            (Self::Success, BadgeVariant::Solid) => "bg-success text-success-foreground",
            (Self::Warning, BadgeVariant::Solid) => "bg-warning text-warning-foreground",
            (Self::Destructive, BadgeVariant::Solid) => {
                "bg-destructive text-destructive-foreground"
            }
            (Self::Info, BadgeVariant::Solid) => "bg-info text-info-foreground",
        }
    }

    fn dot_class(self) -> &'static str {
        match self {
            Self::Neutral => "bg-muted-foreground",
            Self::Primary => "bg-primary",
            Self::Success => "bg-success",
            Self::Warning => "bg-warning",
            Self::Destructive => "bg-destructive",
            Self::Info => "bg-info",
        }
    }
}

#[component]
pub fn Badge(
    #[props(default)] tone: Option<BadgeTone>,
    #[props(default)] variant: BadgeVariant,
    #[props(default)] size: BadgeSize,
    #[props(default)] dot: bool,
    #[props(default)] pulse: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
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
        let mapped_tone = match tone {
            None => SemanticTone::Default,
            Some(BadgeTone::Neutral) => SemanticTone::Muted,
            Some(BadgeTone::Primary) => SemanticTone::Primary,
            Some(BadgeTone::Success) => SemanticTone::Success,
            Some(BadgeTone::Warning) => SemanticTone::Warning,
            Some(BadgeTone::Destructive) => SemanticTone::Destructive,
            Some(BadgeTone::Info) => SemanticTone::Info,
        };
        return rsx! {
            Row {
                id,
                role: SurfaceRole::Badge,
                tone: mapped_tone,
                padding: SurfaceInsets::from((1, 0)),
                if dot {
                    Text {
                        text: "● ".to_string(),
                        tone: mapped_tone,
                    }
                }
                {children}
            }
        };
    }
    let base = if let Some(tone) = tone {
        cn([
            "inline-flex shrink-0 items-center justify-center gap-1.5 rounded-full font-medium tracking-[-0.005em] transition-colors duration-150",
            size.class(),
            tone.style(variant),
        ])
    } else {
        "inline-flex shrink-0 items-center justify-center".to_string()
    };
    let merged = Attributes::new().class(base).merge(attributes);
    let dot_tone = tone.unwrap_or_default().dot_class();
    rsx! {
        span { ..merged,
            if dot {
                span { class: "relative inline-flex size-1.5 shrink-0 items-center justify-center",
                    if pulse {
                        span { class: cn(["absolute inline-flex size-full animate-ping rounded-full opacity-60 motion-reduce:animate-none", dot_tone]) }
                    }
                    span { class: cn(["relative inline-flex size-1.5 rounded-full", dot_tone]) }
                }
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn BadgeDemo() -> Element {
        rsx! {
            Badge { tone: BadgeTone::Success, dot: true, pulse: true, "Online" }
        }
    }

    #[test]
    fn badge_renders_semantic_tone_and_pulsing_dot() {
        let mut dom = VirtualDom::new(BadgeDemo);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("Online"), "{html}");
        assert!(html.contains("animate-ping"), "{html}");
        assert!(html.contains("bg-success"), "{html}");
    }
}
