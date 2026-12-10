use crate::{GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story};
use dioxus::prelude::*;
use vmux_ui::components::data_table::{
    DataTable, DataTableColumn, DataTableRow, SortDirection, SortSpec,
};
use vmux_ui::components::pagination::{InfiniteSentinel, Pagination};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::hooks::{
    InfiniteQueryBinding, InfiniteQueryView, MutationBinding, MutationView, MutationViewStatus,
    QueryBinding, QueryView, QueryViewStatus, send, use_infinite_query, use_mutation, use_query,
};

struct GalleryCratesQuery;

impl QueryBinding for GalleryCratesQuery {
    type State = GalleryUiState;
    type Key = u64;
    type Data = Vec<DataTableRow>;
    type Error = String;
    type FetchEvent = GalleryClickRequest;

    fn view(ui: &GalleryUiState) -> QueryView<Vec<DataTableRow>, String> {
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
    }

    fn fetch_event(key: &u64, force: bool) -> GalleryClickRequest {
        GalleryClickRequest {
            revision: *key,
            label: if force {
                "GalleryCratesQuery.refetch".into()
            } else {
                "GalleryCratesQuery.fetch".into()
            },
        }
    }
}

struct GalleryFeedQuery;

impl InfiniteQueryBinding for GalleryFeedQuery {
    type State = GalleryUiState;
    type Key = u64;
    type Page = usize;
    type Error = String;
    type FetchEvent = GalleryClickRequest;
    type NextPageEvent = GalleryClickRequest;

    fn view(ui: &GalleryUiState) -> InfiniteQueryView<usize, String> {
        InfiniteQueryView {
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
        }
    }

    fn fetch_event(key: &u64, _force: bool) -> GalleryClickRequest {
        GalleryClickRequest {
            revision: *key,
            label: "GalleryFeedQuery.fetch".into(),
        }
    }

    fn next_page_event(key: &u64) -> GalleryClickRequest {
        GalleryClickRequest {
            revision: *key,
            label: "GalleryFeedQuery.next".into(),
        }
    }
}

struct GalleryRowSelectMutation;

impl MutationBinding for GalleryRowSelectMutation {
    type State = GalleryUiState;
    type Input = (u64, String);
    type Output = String;
    type Error = String;
    type TriggerEvent = GalleryClickRequest;

    fn view(ui: &GalleryUiState) -> MutationView<String, String> {
        MutationView {
            status: if ui.checked {
                MutationViewStatus::Pending
            } else {
                MutationViewStatus::Idle
            },
            data: None,
            error: None,
        }
    }

    fn trigger_event((revision, id): (u64, String)) -> GalleryClickRequest {
        GalleryClickRequest {
            revision,
            label: format!("DataTable.select:{id}"),
        }
    }
}

#[component]
pub(crate) fn CollectionPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let crates_query = use_query::<GalleryCratesQuery>(revision);
    let feed_query = use_infinite_query::<GalleryFeedQuery>(revision);
    let select_mutation = use_mutation::<GalleryRowSelectMutation>();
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
    let table_rows = crates_query.data().unwrap_or_default();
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
                        loading: crates_query.is_loading() || select_mutation.is_pending(),
                        has_more: feed_query.has_next(),
                        loading_more: feed_query.is_loading_more(),
                        on_toggle_select: move |id: String| {
                            select_mutation.mutate((revision, id));
                        },
                        on_row_click: move |id| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.row:{id}"),
                            });
                        },
                        on_load_more: move |_| feed_query.fetch_next(),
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
                        has_more: feed_query.has_next(),
                        loading_more: feed_query.is_loading_more(),
                        class: "rounded-lg bg-card ring-1 ring-border/70",
                        on_load_more: move |_| feed_query.fetch_next(),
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
                            has_more: feed_query.has_next(),
                            loading: feed_query.is_loading_more(),
                            disabled: state.disabled,
                            on_load_more: move |_| feed_query.fetch_next(),
                        }
                    }
                },
                _ => rsx! {},
            }
        }
    }
}
