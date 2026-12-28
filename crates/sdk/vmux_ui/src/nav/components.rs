use crate::cn::cn;
use crate::components::empty_state::{EmptyState, SkeletonRows};
use crate::components::error_boundary::ErrorBoundaryCard;
use crate::i18n::translate;
use crate::icon::LineIcon;
use crate::nav::router::RouteOutletStatus;
#[cfg(feature = "tui")]
use crate::primitives::{Column, Pressable, Text, View};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SemanticTone, SurfaceBorder, SurfaceInsets, SurfaceRole, SurfaceSize, use_renderer,
};
use dioxus::prelude::*;

#[component]
pub fn Outlet(
    #[props(default)] status: RouteOutletStatus,
    #[props(default)] fallback_loading: Option<Element>,
    #[props(default)] fallback_not_found: Option<Element>,
    #[props(default)] children: Option<Element>,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return match status {
            RouteOutletStatus::Ready => rsx! {
                View {
                    width: SurfaceSize::Fill,
                    {children}
                }
            },
            RouteOutletStatus::Loading => {
                if let Some(custom) = fallback_loading {
                    return rsx! {
                        View {
                            width: SurfaceSize::Fill,
                            {custom}
                        }
                    };
                }
                rsx! {
                    Column {
                        width: SurfaceSize::Fill,
                        padding: SurfaceInsets::from((1, 1)),
                        gap: 1,
                        role: SurfaceRole::Surface,
                        Text {
                            text: "████████████".to_string(),
                            tone: SemanticTone::Muted,
                            dim: true,
                        }
                        Text {
                            text: "██████████████████".to_string(),
                            tone: SemanticTone::Muted,
                            dim: true,
                        }
                        Text {
                            text: "██████████████".to_string(),
                            tone: SemanticTone::Muted,
                            dim: true,
                        }
                    }
                }
            }
            RouteOutletStatus::NotFound => {
                if let Some(custom) = fallback_not_found {
                    return rsx! {
                        View {
                            width: SurfaceSize::Fill,
                            {custom}
                        }
                    };
                }
                rsx! {
                    Column {
                        width: SurfaceSize::Fill,
                        padding: SurfaceInsets::from((1, 1)),
                        gap: 1,
                        role: SurfaceRole::Surface,
                        Text {
                            text: translate("error-page-not-found"),
                            tone: SemanticTone::Muted,
                            bold: true,
                        }
                    }
                }
            }
            RouteOutletStatus::Error(message) => rsx! {
                Column {
                    width: SurfaceSize::Fill,
                    padding: SurfaceInsets::from((1, 1)),
                    gap: 1,
                    border: SurfaceBorder::Rounded,
                    role: SurfaceRole::Surface,
                    tone: SemanticTone::Destructive,
                    Text {
                        text: translate("ui-error-boundary-title"),
                        tone: SemanticTone::Destructive,
                        bold: true,
                    }
                    if !message.is_empty() {
                        Text {
                            text: message,
                            tone: SemanticTone::Muted,
                            dim: true,
                        }
                    }
                }
            },
        };
    }

    match status {
        RouteOutletStatus::Ready => rsx! {
            div {
                "data-vmux-outlet": "ready",
                class: "flex min-h-0 w-full flex-1 flex-col",
                {children}
            }
        },
        RouteOutletStatus::Loading => {
            if let Some(custom) = fallback_loading {
                return rsx! {
                    div {
                        role: "status",
                        aria_busy: "true",
                        "data-vmux-outlet": "loading",
                        class: "flex min-h-0 w-full flex-1 flex-col",
                        {custom}
                    }
                };
            }
            rsx! {
                div {
                    "data-vmux-outlet": "loading",
                    class: "flex min-h-0 w-full flex-1 flex-col p-4",
                    SkeletonRows {
                        count: 4,
                        row_height: 36,
                    }
                }
            }
        }
        RouteOutletStatus::NotFound => {
            if let Some(custom) = fallback_not_found {
                return rsx! {
                    div {
                        "data-vmux-outlet": "not-found",
                        class: "flex min-h-0 w-full flex-1 flex-col",
                        {custom}
                    }
                };
            }
            rsx! {
                div {
                    "data-vmux-outlet": "not-found",
                    class: "flex min-h-0 w-full flex-1 flex-col items-center justify-center",
                    EmptyState {
                        title: translate("error-page-not-found"),
                        icon: Some(LineIcon::Search),
                    }
                }
            }
        }
        RouteOutletStatus::Error(message) => rsx! {
            div {
                "data-vmux-outlet": "error",
                class: "flex min-h-0 w-full flex-1 flex-col items-center justify-center",
                ErrorBoundaryCard {
                    title: translate("ui-error-boundary-title"),
                    summary: message,
                }
            }
        },
    }
}

#[component]
pub fn NavLink(
    to: String,
    #[props(default)] active: bool,
    #[props(default = true)] preload_on_hover: bool,
    on_navigate: EventHandler<String>,
    #[props(default)] on_preload: Option<EventHandler<String>>,
    children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let press_target = to.clone();
        let focus_target = to;
        return rsx! {
            Pressable {
                active,
                html_role: Some("link".to_string()),
                on_press: move |()| on_navigate.call(press_target.clone()),
                on_focus: move |()| {
                    if preload_on_hover
                        && let Some(handler) = on_preload
                    {
                        handler.call(focus_target.clone());
                    }
                },
                {children}
            }
        };
    }

    let click_target = to.clone();
    let hover_target = to.clone();
    let focus_target = to.clone();
    let classes = cn([
        "inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-ui-sm transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
        if active {
            "bg-surface-selected font-medium text-foreground"
        } else {
            "text-muted-foreground hover:bg-surface-hover hover:text-foreground"
        },
    ]);

    rsx! {
        a {
            href: "{to}",
            aria_current: active.then_some("page"),
            "data-vmux-nav-link": "",
            "data-active": active.then_some("true"),
            "data-preload": preload_on_hover.then_some("hover"),
            class: "{classes}",
            onclick: move |event: MouseEvent| {
                event.prevent_default();
                on_navigate.call(click_target.clone());
            },
            onmouseenter: move |_| {
                if preload_on_hover
                    && let Some(handler) = on_preload
                {
                    handler.call(hover_target.clone());
                }
            },
            onfocus: move |_| {
                if preload_on_hover
                    && let Some(handler) = on_preload
                {
                    handler.call(focus_target.clone());
                }
            },
            {children}
        }
    }
}
