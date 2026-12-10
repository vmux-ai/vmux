use crate::{GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story};
use dioxus::prelude::*;
use vmux_ui::components::data_table::{DataTable, DataTableColumn, DataTableRow, SortSpec};
use vmux_ui::components::pagination::{InfiniteSentinel, Pagination};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::hooks::{
    InfiniteQueryView, QueryView, QueryViewStatus, send, use_infinite_query_view, use_query_view,
};

#[component]
pub(crate) fn CollectionPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let mut sort = use_signal(|| None::<SortSpec>);
    let mut selected = use_signal(Vec::<String>::new);
    let query_view = use_query_view::<GalleryUiState, Vec<DataTableRow>, String>(|ui| {
        let rows = (0..120)
            .map(|index| DataTableRow {
                id: format!("crate-{index}"),
                cells: vec![
                    format!("vmux_crate_{index:03}"),
                    if index % 2 == 0 {
                        "MIT OR Apache-2.0".into()
                    } else {
                        "GPL-3.0-or-later".into()
                    },
                    format!("v0.0.{}", 35 + (index % 4)),
                ],
            })
            .collect();
        QueryView {
            status: if ui.checked {
                QueryViewStatus::Pending
            } else {
                QueryViewStatus::Ready
            },
            data: (!ui.checked).then_some(rows),
            error: None,
            revision: ui.revision,
        }
    });
    let infinite_view =
        use_infinite_query_view::<GalleryUiState, usize, String>(|ui| InfiniteQueryView {
            status: if ui.checked {
                QueryViewStatus::Refreshing
            } else {
                QueryViewStatus::Ready
            },
            pages: vec![1, 2],
            has_next: true,
            has_prev: false,
            error: None,
            revision: ui.revision,
        });
    let active_page = match state.choice.as_str() {
        "two" => 6,
        "three" => 12,
        _ => 1,
    };
    let jump_index = state.checked.then_some(48);
    let current_query = query_view();
    let current_infinite = infinite_view();
    let table_rows = current_query.data.clone().unwrap_or_default();
    let columns = vec![
        DataTableColumn::new("name", "Crate").sortable(),
        DataTableColumn::new("license", "License")
            .sortable()
            .width("w-40 shrink-0"),
        DataTableColumn::new("version", "Version")
            .sortable()
            .width("w-24 shrink-0"),
    ];

    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::DataTable => rsx! {
                    DataTable {
                        columns,
                        rows: table_rows,
                        sort: sort(),
                        on_sort_change: move |next| sort.set(next),
                        filter: state.text.clone(),
                        selected_ids: selected(),
                        loading: current_query.is_loading(),
                        has_more: current_infinite.has_next,
                        loading_more: current_infinite.is_loading_more(),
                        on_toggle_select: move |id: String| {
                            let mut list = selected.write();
                            if let Some(pos) = list.iter().position(|item| item == &id) {
                                list.remove(pos);
                            } else {
                                list.push(id);
                            }
                        },
                        on_row_click: move |id| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.row:{id}"),
                            });
                        },
                        on_load_more: move |_| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: "DataTable.load_more".into(),
                            });
                        },
                    }
                },
                Story::VirtualList => rsx! {
                    VirtualList {
                        item_count: 1000,
                        item_height: 40.0,
                        viewport_height: 280.0,
                        overscan: 4,
                        scroll_to_index: jump_index,
                        scroll_align: VirtualScrollAlign::Center,
                        has_more: current_infinite.has_next,
                        loading_more: current_infinite.is_loading_more(),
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
                            has_more: current_infinite.has_next,
                            loading: current_infinite.is_loading_more(),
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
