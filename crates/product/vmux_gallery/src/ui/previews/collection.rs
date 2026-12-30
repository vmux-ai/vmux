use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::data_table::{
    DataTable, DataTableAlign, DataTableColumn, DataTableRow, SortDirection, SortSpec,
};
use vmux_ui::components::pagination::{InfiniteSentinel, Pagination};
use vmux_ui::components::tree_view::{FlatTreeRow, VirtualTree};
use vmux_ui::components::virtual_list::{
    GridVirtualCell, VirtualGrid, VirtualList, VirtualListRow, VirtualScrollAlign,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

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
        DataTableColumn {
            id: "name".into(),
            label: "Crate".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "license".into(),
            label: "License".into(),
            sortable: true,
            width_class: "w-40 shrink-0".into(),
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "version".into(),
            label: "Version".into(),
            sortable: true,
            align: DataTableAlign::Right,
            width_class: "w-24 shrink-0".into(),
            ..DataTableColumn::default()
        },
    ];
    let hidden_columns = if state.choice == "three" {
        vec!["license".to_string()]
    } else {
        Vec::new()
    };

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
                        hidden_columns,
                        on_toggle_column: move |column_id: String| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.column:{column_id}"),
                            });
                        },
                        selected_ids,
                        loading: state.checked,
                        has_more: true,
                        loading_more: state.checked,
                        on_toggle_row: move |id: String| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.select:{id}"),
                            });
                        },
                        on_toggle_all: move |selected: bool| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("DataTable.select_all:{selected}"),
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
                    div { class: "space-y-6",
                        VirtualListShowcase {
                            revision,
                            checked: state.checked,
                        }
                        VirtualTreeShowcase {
                            revision,
                            checked: state.checked,
                        }
                        VirtualGridShowcase {
                            revision,
                        }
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

#[component]
fn VirtualListShowcase(revision: u64, checked: bool) -> Element {
    let total_rows: usize = 1_000;
    let section_stride: usize = 25;
    let sticky_indices: Vec<usize> = (0..total_rows).step_by(section_stride).collect();
    let measured_heights: Vec<Option<f64>> = (0..total_rows)
        .map(|idx| {
            if idx.is_multiple_of(section_stride) {
                Some(32.0)
            } else if idx.is_multiple_of(3) {
                Some(56.0)
            } else {
                Some(40.0)
            }
        })
        .collect();
    let pinned_index = if checked { 48 } else { 12 };
    let jump_index = checked.then_some(pinned_index);
    let sample_label = translate("gallery-sample");
    let pinned_label = translate("inspector-pinned");

    rsx! {
        section { class: "space-y-2",
            header { class: "flex items-center justify-between gap-2",
                div { class: "flex items-center gap-2",
                    h3 { class: "text-ui-xs font-semibold text-foreground", "VirtualList" }
                    Badge { class: "rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        {translate_with(
                            "common-items",
                            &[("count", TranslationValue::Number(total_rows as i64))],
                        )}
                    }
                }
                Badge { class: "rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                    "{pinned_label} #{pinned_index + 1}"
                }
            }
            VirtualList {
                item_count: total_rows,
                item_height: 40.0,
                viewport_height: 280.0,
                overscan: 4,
                measured_heights,
                sticky_indices,
                pinned_indices: vec![pinned_index],
                scroll_to_index: jump_index,
                scroll_align: VirtualScrollAlign::Center,
                has_more: true,
                loading_more: checked,
                skeleton_tail_count: 3,
                role: "list".to_string(),
                item_role: "listitem".to_string(),
                class: "rounded-lg bg-card ring-1 ring-border/70",
                on_load_more: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "VirtualList.load_more".into(),
                    });
                },
                render_row: move |row: VirtualListRow| {
                    let is_section = row.index.is_multiple_of(section_stride);
                    if is_section {
                        let group = row.index / section_stride + 1;
                        return rsx! {
                            div { class: "flex h-8 items-center justify-between border-b border-border/60 bg-surface-subtle px-3 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground",
                                span { "#{group:02}" }
                                span { class: "font-mono text-[10px]", "{row.offset_top as i64}px" }
                            }
                        };
                    }
                    let is_tall = row.index.is_multiple_of(3);
                    let row_class = if row.is_pinned {
                        "flex w-full cursor-pointer items-center justify-between border-b border-border/50 bg-surface-hover px-3 text-left text-ui-xs text-foreground"
                    } else {
                        "flex w-full cursor-pointer items-center justify-between border-b border-border/50 px-3 text-left text-ui-xs text-foreground hover:bg-surface-subtle"
                    };
                    let row_height = row.height;
                    let idx = row.index;
                    rsx! {
                        button {
                            r#type: "button",
                            style: "height: {row_height}px;",
                            class: "{row_class}",
                            onclick: move |_| {
                                let _ = send(&GalleryClickRequest {
                                    revision,
                                    label: format!("VirtualList.row:{idx}"),
                                });
                            },
                            div { class: "flex min-w-0 flex-col gap-0.5",
                                span { class: "truncate font-medium", "#{idx + 1} · {sample_label}" }
                                if is_tall {
                                    span { class: "truncate font-mono text-[10px] text-muted-foreground",
                                        "{row_height as i64}px"
                                    }
                                }
                            }
                            span { class: "shrink-0 font-mono text-muted-foreground", "{row.offset_top as i64}px" }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn VirtualTreeShowcase(revision: u64, checked: bool) -> Element {
    let mut rows = Vec::with_capacity(240);
    let mut sticky_indices = Vec::new();
    for group in 0..24_usize {
        sticky_indices.push(rows.len());
        rows.push(FlatTreeRow {
            id: format!("module-{group:02}"),
            label: format!("vmux_module_{group:02}"),
            badge: Some(if checked { "9" } else { "0" }.into()),
            depth: 0,
            has_children: true,
            expanded: checked,
        });
        if checked {
            for child in 0..9_usize {
                rows.push(FlatTreeRow {
                    id: format!("module-{group:02}-item-{child}"),
                    label: format!("system_{child}.rs"),
                    badge: Some(format!("L{}", (child + 1) * 12)),
                    depth: 1,
                    has_children: false,
                    expanded: false,
                });
            }
        }
    }
    let row_count = rows.len();

    rsx! {
        section { class: "space-y-2",
            header { class: "flex items-center justify-between gap-2",
                div { class: "flex items-center gap-2",
                    h3 { class: "text-ui-xs font-semibold text-foreground", "VirtualTree" }
                    Badge { class: "rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        {translate_with(
                            "common-items",
                            &[("count", TranslationValue::Number(row_count as i64))],
                        )}
                    }
                }
            }
            VirtualTree {
                rows,
                selected_id: Some("module-00".to_string()),
                row_height: 30.0,
                viewport_height: 210.0,
                overscan: 4,
                sticky_indices,
                has_more: true,
                loading_more: checked,
                on_toggle_expand: move |_| {
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: !checked,
                    });
                },
                on_select: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("VirtualTree.select:{id}"),
                    });
                },
                on_load_more: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "VirtualTree.load_more".into(),
                    });
                },
            }
        }
    }
}

#[component]
fn VirtualGridShowcase(revision: u64) -> Element {
    rsx! {
        section { class: "space-y-2",
            header { class: "flex items-center justify-between gap-2",
                div { class: "flex items-center gap-2",
                    h3 { class: "text-ui-xs font-semibold text-foreground", "VirtualGrid" }
                    Badge { class: "rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        "200 × 40"
                    }
                }
            }
            VirtualGrid {
                row_count: 200,
                row_height: 36.0,
                col_count: 40,
                col_width: 112.0,
                viewport_height: 216.0,
                viewport_width: 720.0,
                row_overscan: 2,
                col_overscan: 2,
                class: "rounded-lg bg-card ring-1 ring-border/70",
                render_cell: move |cell: GridVirtualCell| {
                    let row = cell.row;
                    let col = cell.col;
                    let tone = if (row + col).is_multiple_of(2) {
                        "bg-card"
                    } else {
                        "bg-surface-subtle"
                    };
                    rsx! {
                        button {
                            r#type: "button",
                            class: "flex h-full w-full cursor-pointer items-center justify-between border-b border-r border-border/40 px-2.5 font-mono text-[11px] text-foreground transition-colors hover:bg-surface-hover {tone}",
                            onclick: move |_| {
                                let _ = send(&GalleryClickRequest {
                                    revision,
                                    label: format!("VirtualGrid.cell:{row},{col}"),
                                });
                            },
                            span { "R{row + 1}" }
                            span { class: "text-muted-foreground", "C{col + 1}" }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn virtual_list_gallery_story_showcases_virtual_list_tree_and_grid_with_bounded_dom() {
        let state = GalleryUiState {
            story: Story::VirtualList,
            checked: true,
            ..Default::default()
        };
        let mut dom =
            VirtualDom::new_with_props(CollectionPreview, CollectionPreviewProps { state });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        assert!(html.contains("data-vmux-virtual-list"), "{html}");
        assert!(html.contains("data-vmux-virtual-sticky=\"true\""), "{html}");
        assert!(html.contains("data-vmux-virtual-pinned=\"true\""), "{html}");
        assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
        assert!(html.contains("data-vmux-tree-view"), "{html}");
        assert!(html.contains("data-vmux-virtual-grid"), "{html}");
        assert!(html.contains("aria-rowcount=\"200\""), "{html}");
        assert!(html.contains("aria-colcount=\"40\""), "{html}");
        assert!(!html.contains("Loading"), "{html}");
    }

    #[test]
    fn data_table_gallery_story_renders_sortable_selectable_table() {
        let state = GalleryUiState {
            story: Story::DataTable,
            choice: "two".into(),
            ..Default::default()
        };
        let mut dom =
            VirtualDom::new_with_props(CollectionPreview, CollectionPreviewProps { state });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-data-table"), "{html}");
        assert!(html.contains("vmux_crate_000"), "{html}");
    }
}
