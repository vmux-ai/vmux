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

impl From<BadgeSize> for &'static str {
    fn from(value: BadgeSize) -> Self {
        match value {
            BadgeSize::Xs => "px-1.5 py-0.5 text-ui-xxs",
            BadgeSize::Sm => "px-2 py-0.5 text-ui-xs",
            BadgeSize::Md => "px-2.5 py-1 text-ui-sm",
        }
    }
}

impl From<BadgeTone> for &'static str {
    fn from(value: BadgeTone) -> Self {
        match value {
            BadgeTone::Neutral => "bg-muted-foreground",
            BadgeTone::Primary => "bg-primary",
            BadgeTone::Success => "bg-success",
            BadgeTone::Warning => "bg-warning",
            BadgeTone::Destructive => "bg-destructive",
            BadgeTone::Info => "bg-info",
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
        let tone_style = match (tone, variant) {
            (BadgeTone::Neutral, BadgeVariant::Soft) => {
                "bg-surface-subtle text-muted-foreground ring-1 ring-inset ring-border"
            }
            (BadgeTone::Primary, BadgeVariant::Soft) => {
                "bg-surface-hover text-foreground ring-1 ring-inset ring-border"
            }
            (BadgeTone::Success, BadgeVariant::Soft) => {
                "bg-success-subtle text-success ring-1 ring-inset ring-success-border"
            }
            (BadgeTone::Warning, BadgeVariant::Soft) => {
                "bg-warning-subtle text-warning ring-1 ring-inset ring-warning-border"
            }
            (BadgeTone::Destructive, BadgeVariant::Soft) => {
                "bg-destructive-subtle text-destructive ring-1 ring-inset ring-destructive-border"
            }
            (BadgeTone::Info, BadgeVariant::Soft) => {
                "bg-info-subtle text-info ring-1 ring-inset ring-info-border"
            }
            (BadgeTone::Neutral, BadgeVariant::Outline) => {
                "border border-border text-muted-foreground"
            }
            (BadgeTone::Primary, BadgeVariant::Outline) => {
                "border border-border-strong text-foreground"
            }
            (BadgeTone::Success, BadgeVariant::Outline) => {
                "border border-success-border text-success"
            }
            (BadgeTone::Warning, BadgeVariant::Outline) => {
                "border border-warning-border text-warning"
            }
            (BadgeTone::Destructive, BadgeVariant::Outline) => {
                "border border-destructive-border text-destructive"
            }
            (BadgeTone::Info, BadgeVariant::Outline) => "border border-info-border text-info",
            (BadgeTone::Neutral, BadgeVariant::Solid) => "bg-secondary text-secondary-foreground",
            (BadgeTone::Primary, BadgeVariant::Solid) => "bg-primary text-primary-foreground",
            (BadgeTone::Success, BadgeVariant::Solid) => "bg-success text-success-foreground",
            (BadgeTone::Warning, BadgeVariant::Solid) => "bg-warning text-warning-foreground",
            (BadgeTone::Destructive, BadgeVariant::Solid) => {
                "bg-destructive text-destructive-foreground"
            }
            (BadgeTone::Info, BadgeVariant::Solid) => "bg-info text-info-foreground",
        };
        cn([
            "inline-flex shrink-0 items-center justify-center gap-1.5 rounded-full font-medium tracking-[-0.005em] transition-colors duration-150",
            <&str>::from(size),
            tone_style,
        ])
    } else {
        "inline-flex shrink-0 items-center justify-center".to_string()
    };
    let merged = Attributes::new().class(base).merge(attributes);
    let dot_tone = <&str>::from(tone.unwrap_or_default());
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
