use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::components::skeleton::Skeleton;
use crate::icon::{LineIcon, LineIconView};
#[cfg(feature = "tui")]
use crate::primitives::{Column, Text};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SemanticTone, SurfaceInsets, SurfaceRole, SurfaceSize, use_renderer,
};
use dioxus::prelude::*;

const SKELETON_TITLE_WIDTHS: [&str; 4] = ["w-2/5", "w-3/5", "w-1/2", "w-2/3"];
const SKELETON_SUBTITLE_WIDTHS: [&str; 4] = ["w-3/5", "w-2/5", "w-2/3", "w-1/2"];

#[component]
pub fn EmptyState(
    title: String,
    #[props(default)] description: String,
    #[props(default)] detail: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] action_label: Option<String>,
    #[props(default)] on_action: Option<EventHandler<()>>,
    #[props(default = rsx! {})] action: Element,
    #[props(default)] class: String,
) -> Element {
    let body = if !description.is_empty() {
        description
    } else {
        detail
    };

    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            Column {
                width: SurfaceSize::Fill,
                padding: SurfaceInsets::from((1, 1)),
                gap: 1,
                role: SurfaceRole::Surface,
                Text {
                    text: title,
                    tone: SemanticTone::Muted,
                }
                if !body.is_empty() {
                    Text {
                        text: body,
                        tone: SemanticTone::Muted,
                        dim: true,
                    }
                }
                if let (Some(label), Some(handler)) = (action_label, on_action) {
                    Button {
                        variant: ButtonVariant::Primary,
                        on_press: move |()| handler.call(()),
                        "{label}"
                    }
                }
                {action}
            }
        };
    }

    rsx! {
        div {
            "data-vmux-empty-state": "",
            class: cn([
                "flex flex-col items-center justify-center gap-2.5 px-6 py-12 text-center",
                class.as_str(),
            ]),
            if let Some(icon) = icon {
                span {
                    aria_hidden: "true",
                    class: "flex size-10 items-center justify-center rounded-xl bg-surface-subtle text-muted-foreground ring-1 ring-border",
                    LineIconView {
                        icon,
                        class: "size-5".to_string(),
                    }
                }
            }
            div { class: "text-ui font-medium text-foreground-secondary", "{title}" }
            if !body.is_empty() {
                p { class: "m-0 max-w-sm text-ui-sm leading-relaxed text-muted-foreground/80", "{body}" }
            }
            if let (Some(label), Some(handler)) = (action_label, on_action) {
                Button {
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    class: "mt-1",
                    "data-vmux-empty-action": "",
                    onclick: move |_| handler.call(()),
                    "{label}"
                }
            }
            {action}
        }
    }
}

#[component]
pub fn SkeletonRows(
    #[props(default = 5)] count: usize,
    #[props(default = 40)] row_height: u32,
    #[props(default)] show_avatar: bool,
    #[props(default)] show_trailing: bool,
    #[props(default)] class: String,
) -> Element {
    let clamped_height = row_height.max(16);

    rsx! {
        div {
            role: "status",
            aria_busy: "true",
            "data-vmux-skeleton-rows": "{count}",
            "data-vmux-loading-surface": "",
            class: cn(["flex w-full flex-col gap-2", class.as_str()]),
            for index in 0..count {
                {
                    let title_width = SKELETON_TITLE_WIDTHS[index % SKELETON_TITLE_WIDTHS.len()];
                    let subtitle_width =
                        SKELETON_SUBTITLE_WIDTHS[index % SKELETON_SUBTITLE_WIDTHS.len()];
                    rsx! {
                        div {
                            key: "skeleton-row-{index}",
                            "data-vmux-skeleton-row": "{index}",
                            class: "flex items-center gap-3 rounded-lg bg-surface-subtle/70 px-3 py-2",
                            style: "min-height:{clamped_height}px;",
                            if show_avatar {
                                Skeleton {
                                    "data-vmux-skeleton-avatar": "",
                                    class: "size-7 shrink-0 rounded-full bg-surface-hover motion-reduce:animate-none",
                                }
                            }
                            div { class: "flex min-w-0 flex-1 flex-col gap-1.5",
                                Skeleton {
                                    class: cn([
                                        "h-3 rounded bg-surface-hover motion-reduce:animate-none",
                                        title_width,
                                    ]),
                                }
                                Skeleton {
                                    class: cn([
                                        "h-2.5 rounded bg-surface-subtle motion-reduce:animate-none",
                                        subtitle_width,
                                    ]),
                                }
                            }
                            if show_trailing {
                                Skeleton {
                                    "data-vmux-skeleton-trailing": "",
                                    class: "h-5 w-14 shrink-0 rounded-md bg-surface-hover motion-reduce:animate-none",
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[component]
    fn EmptyStateFixture() -> Element {
        let mut created = use_signal(|| 0usize);
        rsx! {
            EmptyState {
                icon: Some(LineIcon::Inbox),
                title: "No bookmarks yet".to_string(),
                description: "Save pages you want to revisit quickly.".to_string(),
                action_label: Some("Add bookmark".to_string()),
                on_action: move |_| created.set(created() + 1),
            }
            div { "created={created}" }
        }
    }

    #[component]
    fn SkeletonRowsFixture() -> Element {
        rsx! {
            SkeletonRows {
                count: 4,
                row_height: 44,
                show_avatar: true,
                show_trailing: true,
            }
        }
    }

    #[test]
    fn empty_state_renders_icon_copy_and_primary_action() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(EmptyStateFixture);
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-empty-state"), "{html}");
        assert!(html.contains("No bookmarks yet"), "{html}");
        assert!(
            html.contains("Save pages you want to revisit quickly."),
            "{html}"
        );
        assert!(html.contains("Add bookmark"), "{html}");

        let action_btn = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute { name, id, .. } if *name == "data-vmux-empty-action" => {
                    Some(*id)
                }
                _ => None,
            })
            .expect("empty state primary action button");
        let click = Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        );
        dom.runtime().handle_event("click", click, action_btn);
        dom.render_immediate_to_vec();
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains("created=1"), "{updated}");
    }

    #[test]
    fn skeleton_rows_sets_aria_busy_geometry_and_has_no_loading_text() {
        let mut dom = VirtualDom::new(SkeletonRowsFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("aria-busy=\"true\""), "{html}");
        assert!(html.contains("data-vmux-skeleton-rows=\"4\""), "{html}");
        assert_eq!(html.matches("data-vmux-skeleton-row=\"").count(), 4);
        assert_eq!(html.matches("data-vmux-skeleton-avatar").count(), 4);
        assert_eq!(html.matches("data-vmux-skeleton-trailing").count(), 4);
        assert!(html.contains("min-height:44px;"), "{html}");
        assert!(html.contains("motion-reduce:animate-none"), "{html}");
        assert!(!html.contains("Loading"), "{html}");
        assert!(!html.contains(">loading"), "{html}");
    }
}
