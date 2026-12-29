use crate::cn::cn;
use crate::components::skeleton::Skeleton;
use crate::i18n::{TranslationValue, translate, translate_with};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaginationWindow {
    pub current_page: usize,
    pub total_pages: usize,
    pub sibling_count: usize,
}

impl From<PaginationWindow> for Vec<Option<usize>> {
    fn from(window: PaginationWindow) -> Self {
        if window.total_pages == 0 {
            return Vec::new();
        }
        let current = window.current_page.clamp(1, window.total_pages);
        let max_visible = window.sibling_count.saturating_mul(2).saturating_add(5);
        if window.total_pages <= max_visible {
            return (1..=window.total_pages).map(Some).collect();
        }

        let left_sibling = current.saturating_sub(window.sibling_count).max(1);
        let right_sibling = current
            .saturating_add(window.sibling_count)
            .min(window.total_pages);
        let show_left_dots = left_sibling > 2;
        let show_right_dots = right_sibling < window.total_pages.saturating_sub(1);

        let mut slots = Vec::with_capacity(max_visible);
        if !show_left_dots && show_right_dots {
            let left_end = window.sibling_count.saturating_mul(2).saturating_add(3);
            for page in 1..=left_end {
                slots.push(Some(page));
            }
            slots.push(None);
            slots.push(Some(window.total_pages));
            return slots;
        }

        if show_left_dots && !show_right_dots {
            let right_count = window.sibling_count.saturating_mul(2).saturating_add(3);
            let right_start = window
                .total_pages
                .saturating_sub(right_count)
                .saturating_add(1);
            slots.push(Some(1));
            slots.push(None);
            for page in right_start..=window.total_pages {
                slots.push(Some(page));
            }
            return slots;
        }

        slots.push(Some(1));
        slots.push(None);
        for page in left_sibling..=right_sibling {
            slots.push(Some(page));
        }
        slots.push(None);
        slots.push(Some(window.total_pages));
        slots
    }
}

#[component]
pub fn Pagination(
    current_page: usize,
    total_pages: usize,
    on_page_change: EventHandler<usize>,
    #[props(default = 1)] sibling_count: usize,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    if total_pages == 0 {
        return rsx! {};
    }
    let current = current_page.clamp(1, total_pages);
    let slots = Vec::<Option<usize>>::from(PaginationWindow {
        current_page: current,
        total_pages,
        sibling_count,
    });
    let prev_disabled = disabled || current <= 1;
    let next_disabled = disabled || current >= total_pages;

    rsx! {
        nav {
            role: "navigation",
            aria_label: translate("pagination-nav"),
            "data-vmux-pagination": "",
            class: cn(["inline-flex items-center gap-1", class.as_str()]),
            button {
                r#type: "button",
                disabled: prev_disabled,
                aria_label: translate("pagination-prev"),
                class: "inline-flex h-8 cursor-pointer select-none items-center justify-center rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-surface-hover hover:text-foreground active:scale-[0.96] disabled:pointer-events-none disabled:opacity-40",
                onclick: move |_| {
                    if !prev_disabled {
                        on_page_change.call(current.saturating_sub(1));
                    }
                },
                {translate("pagination-prev")}
            }
            for (index, slot) in slots.into_iter().enumerate() {
                match slot {
                    Some(page) => {
                        let is_active = page == current;
                        let page_label = translate_with(
                            "pagination-page",
                            &[("page", TranslationValue::Number(page as i64))],
                        );
                        rsx! {
                            button {
                                key: "page-{page}",
                                r#type: "button",
                                disabled,
                                aria_label: page_label,
                                aria_current: if is_active { "page" } else { "false" },
                                class: if is_active {
                                    "inline-flex h-8 min-w-8 cursor-pointer select-none items-center justify-center rounded-md bg-primary px-2 text-ui-xs font-semibold text-primary-foreground shadow-xs transition-[background-color,color,transform] duration-150 ease-out active:scale-[0.96] disabled:pointer-events-none disabled:opacity-50"
                                } else {
                                    "inline-flex h-8 min-w-8 cursor-pointer select-none items-center justify-center rounded-md px-2 text-ui-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-surface-hover hover:text-foreground active:scale-[0.96] disabled:pointer-events-none disabled:opacity-40"
                                },
                                onclick: move |_| {
                                    if !disabled && page != current {
                                        on_page_change.call(page);
                                    }
                                },
                                "{page}"
                            }
                        }
                    }
                    None => rsx! {
                        span {
                            key: "ellipsis-{index}",
                            aria_hidden: "true",
                            class: "inline-flex h-8 min-w-6 items-center justify-center text-ui-xs text-muted-foreground/60 select-none",
                            "…"
                        }
                    },
                }
            }
            button {
                r#type: "button",
                disabled: next_disabled,
                aria_label: translate("pagination-next"),
                class: "inline-flex h-8 cursor-pointer select-none items-center justify-center rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-surface-hover hover:text-foreground active:scale-[0.96] disabled:pointer-events-none disabled:opacity-40",
                onclick: move |_| {
                    if !next_disabled {
                        on_page_change.call(current.saturating_add(1));
                    }
                },
                {translate("pagination-next")}
            }
        }
    }
}

#[component]
pub fn InfiniteSentinel(
    has_more: bool,
    #[props(default)] loading: bool,
    on_load_more: EventHandler<()>,
    #[props(default = 3)] skeleton_rows: usize,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    if loading {
        let count = skeleton_rows.max(1);
        return rsx! {
            div {
                "data-vmux-infinite-sentinel": "loading",
                class: cn(["space-y-2 py-2", class.as_str()]),
                for index in 0..count {
                    Skeleton { key: "sentinel-skeleton-{index}", class: "h-7 w-full" }
                }
            }
        };
    }
    if !has_more {
        return rsx! {};
    }
    rsx! {
        div {
            "data-vmux-infinite-sentinel": "ready",
            class: cn(["flex items-center justify-center py-2", class.as_str()]),
            button {
                r#type: "button",
                disabled,
                class: "inline-flex h-8 cursor-pointer items-center justify-center rounded-md bg-surface-subtle px-3 text-ui-xs font-medium text-foreground transition-colors hover:bg-surface-active disabled:pointer-events-none disabled:opacity-40",
                onclick: move |_| {
                    if !disabled {
                        on_load_more.call(());
                    }
                },
                {translate("pagination-load-more")}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(current_page: usize, total_pages: usize, sibling_count: usize) -> Vec<Option<usize>> {
        Vec::from(PaginationWindow {
            current_page,
            total_pages,
            sibling_count,
        })
    }

    #[test]
    fn page_window_handles_empty_and_short_ranges_without_ellipsis() {
        assert!(window(1, 0, 1).is_empty());
        assert_eq!(window(1, 1, 1), vec![Some(1)]);
        assert_eq!(
            window(3, 7, 1),
            vec![
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                Some(7)
            ]
        );
    }

    #[test]
    fn page_window_inserts_ellipses_for_start_middle_and_end_positions() {
        assert_eq!(
            window(1, 12, 1),
            vec![Some(1), Some(2), Some(3), Some(4), Some(5), None, Some(12)]
        );
        assert_eq!(
            window(6, 12, 1),
            vec![Some(1), None, Some(5), Some(6), Some(7), None, Some(12)]
        );
        assert_eq!(
            window(12, 12, 1),
            vec![
                Some(1),
                None,
                Some(8),
                Some(9),
                Some(10),
                Some(11),
                Some(12)
            ]
        );
    }

    #[test]
    fn page_window_clamps_out_of_range_current_page() {
        assert_eq!(window(0, 12, 1), window(1, 12, 1));
        assert_eq!(window(99, 12, 1), window(12, 12, 1));
    }
}
