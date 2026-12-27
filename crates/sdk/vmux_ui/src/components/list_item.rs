use dioxus::prelude::*;

use crate::cn::cn;
#[cfg(feature = "tui")]
use crate::primitives::{Pressable, Row, Text};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SemanticTone, SurfaceInsets, SurfaceJustify, SurfaceRole, SurfaceSize, use_renderer,
};
use crate::surface::{SurfaceKeyCode, SurfaceKeyEvent};

#[component]
pub fn ListItem(
    title: String,
    #[props(default)] id: Option<String>,
    #[props(default)] subtitle: Option<String>,
    #[props(default)] meta: Option<String>,
    #[props(default)] selected: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] on_focus: Option<EventHandler<()>>,
    #[props(default)] leading: Option<Element>,
    #[props(default)] trailing: Option<Element>,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            Pressable {
                id,
                width: SurfaceSize::Fill,
                padding: SurfaceInsets::from((1, 0)),
                gap: 1,
                justify: SurfaceJustify::SpaceBetween,
                role: SurfaceRole::Surface,
                tone: if selected {
                    SemanticTone::Primary
                } else {
                    SemanticTone::Default
                },
                disabled,
                active: selected,
                on_press,
                Row {
                    gap: 1,
                    flex_grow: 1.0,
                    if let Some(lead) = leading {
                        {lead}
                    }
                    Text {
                        text: title,
                        tone: if selected {
                            SemanticTone::Primary
                        } else {
                            SemanticTone::Default
                        },
                        bold: selected,
                        dim: disabled,
                    }
                    if let Some(sub) = subtitle {
                        if !sub.is_empty() {
                            Text {
                                text: sub,
                                tone: SemanticTone::Muted,
                                dim: true,
                            }
                        }
                    }
                }
                if let Some(meta_text) = meta {
                    if !meta_text.is_empty() {
                        Text {
                            text: meta_text,
                            tone: SemanticTone::Muted,
                            dim: true,
                        }
                    }
                }
                if let Some(extra) = trailing {
                    {extra}
                }
            }
        };
    }
    let classes = cn([
        "group flex min-h-11 items-center gap-3 border-b border-border/50 px-3 py-2 transition-colors",
        if selected {
            "bg-foreground/[0.06]"
        } else {
            "hover:bg-foreground/[0.03]"
        },
        if disabled {
            "opacity-50 pointer-events-none"
        } else {
            "cursor-pointer"
        },
        &class,
    ]);
    let tab_index = (!disabled).then_some("0");
    rsx! {
        div {
            id,
            role: "listitem",
            tabindex: tab_index,
            aria_selected: selected,
            "data-selected": selected.then_some("true"),
            class: "{classes}",
            onfocus: move |_| {
                if !disabled
                    && let Some(handler) = &on_focus
                {
                    handler.call(());
                }
            },
            onclick: move |_| {
                if !disabled
                    && let Some(handler) = &on_press
                {
                    handler.call(());
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if disabled {
                    return;
                }
                let key = SurfaceKeyEvent::from(event.data().as_ref());
                if matches!(key.code, SurfaceKeyCode::Enter | SurfaceKeyCode::Char(' '))
                    && let Some(handler) = &on_press
                {
                    handler.call(());
                }
            },
            if let Some(lead) = leading {
                {lead}
            }
            div { class: "flex min-w-0 flex-1 flex-col gap-0.5",
                span { class: "truncate text-sm font-medium text-foreground", "{title}" }
                if let Some(sub) = subtitle {
                    if !sub.is_empty() {
                        span { class: "truncate text-xs text-muted-foreground", "{sub}" }
                    }
                }
            }
            if let Some(meta_text) = meta {
                if !meta_text.is_empty() {
                    span { class: "shrink-0 font-mono text-[10px] tabular-nums text-muted-foreground/70", "{meta_text}" }
                }
            }
            if let Some(extra) = trailing {
                {extra}
            }
        }
    }
}
