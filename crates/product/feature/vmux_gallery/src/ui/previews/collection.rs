use crate::{GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story};
use dioxus::prelude::*;
use vmux_ui::components::pagination::{InfiniteSentinel, Pagination};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::hooks::send;

#[component]
pub(crate) fn CollectionPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let active_page = match state.choice.as_str() {
        "two" => 6,
        "three" => 12,
        _ => 1,
    };
    let jump_index = state.checked.then_some(48);
    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::VirtualList => rsx! {
                    VirtualList {
                        item_count: 1000,
                        item_height: 40.0,
                        viewport_height: 280.0,
                        overscan: 4,
                        scroll_to_index: jump_index,
                        scroll_align: VirtualScrollAlign::Center,
                        has_more: true,
                        loading_more: state.checked,
                        class: "rounded-lg bg-card ring-1 ring-border/70",
                        on_load_more: move |_| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: "VirtualList.load_more".into(),
                            });
                        },
                        render_row: move |row: VirtualListRow| rsx! {
                            div { class: "flex h-10 items-center justify-between border-b border-border/50 px-3 text-ui-xs text-foreground",
                                span { class: "font-medium", "Row #{row.index + 1}" }
                                span { class: "font-mono text-muted-foreground", "{row.offset_top as i64}px" }
                            }
                        },
                    }
                },
                Story::Pagination => rsx! {
                    div { class: "space-y-4",
                        Pagination {
                            current_page: active_page,
                            total_pages: 12,
                            disabled: state.disabled,
                            on_page_change: move |page| {
                                let choice = match page {
                                    1..=4 => "one",
                                    5..=8 => "two",
                                    _ => "three",
                                };
                                let _ = send(&GalleryChoiceRequest {
                                    revision,
                                    choice: choice.into(),
                                });
                            },
                        }
                        InfiniteSentinel {
                            has_more: true,
                            loading: state.checked,
                            disabled: state.disabled,
                            on_load_more: move |_| {
                                let _ = send(&GalleryClickRequest {
                                    revision,
                                    label: "InfiniteSentinel.load_more".into(),
                                });
                            },
                        }
                    }
                },
                _ => rsx! {},
            }
        }
    }
}
