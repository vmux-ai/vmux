use crate::{GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story};
use dioxus::prelude::*;
use vmux_ui::components::data_table::{
    DataTable, DataTableColumn, DataTableRow, SortDirection, SortSpec,
};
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
    let table_sort = match state.choice.as_str() {
        "two" => Some(SortSpec {
            column_id: "name".into(),
            direction: SortDirection::Ascending,
        }),
        "three" => Some(SortSpec {
            column_id: "name".into(),
            direction: SortDirection::Descending,
        }),
        _ => None,
    };
    let selected_ids = if state.choice == "two" {
        vec!["crate-0".to_string(), "crate-2".to_string()]
    } else {
        Vec::new()
    };
    let jump_index = state.checked.then_some(48);
    let table_rows: Vec<DataTableRow> = (0..120)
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
                        sort: table_sort,
                        on_sort_change: move |next: Option<SortSpec>| {
                            let choice = match next.map(|spec| spec.direction) {
                                Some(SortDirection::Ascending) => "two",
                                Some(SortDirection::Descending) => "three",
                                None => "one",
                            };
                            let _ = send(&GalleryChoiceRequest {
                                revision,
                                choice: choice.into(),
                            });
                        },
                        filter: state.text.clone(),
                        selected_ids,
                        loading: state.checked,
                        has_more: true,
                        loading_more: state.checked,
                        on_toggle_select: move |id: String| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.select:{id}"),
                            });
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
