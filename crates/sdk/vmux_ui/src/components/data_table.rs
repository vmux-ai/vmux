use crate::cn::cn;
use crate::components::skeleton::Skeleton;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::i18n::translate;
use dioxus::prelude::*;

pub use model::{
    DataTableAlign, DataTableColumn, DataTableQuery, DataTableRow, SortDirection, SortSpec,
};
use parts::{DataTableHeader, DataTableRowView};

mod model;
mod parts;
#[cfg(test)]
mod tests;

#[component]
pub fn DataTable(
    columns: Vec<DataTableColumn>,
    rows: Vec<DataTableRow>,
    #[props(default)] sort: Option<SortSpec>,
    #[props(default)] sort_field: Option<String>,
    #[props(default)] sort_descending: bool,
    #[props(default)] on_sort_change: Option<EventHandler<Option<SortSpec>>>,
    #[props(default)] filter: String,
    #[props(default)] hidden_columns: Vec<String>,
    #[props(default)] on_toggle_column: Option<EventHandler<String>>,
    #[props(default)] selected_ids: Vec<String>,
    #[props(default)] on_toggle_select: Option<EventHandler<String>>,
    #[props(default)] on_toggle_row: Option<EventHandler<String>>,
    #[props(default)] on_toggle_all: Option<EventHandler<bool>>,
    #[props(default)] on_row_click: Option<EventHandler<String>>,
    #[props(default = true)] virtualized: bool,
    #[props(default = 38.0)] row_height: f64,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 4)] overscan: usize,
    #[props(default)] loading: bool,
    #[props(default)] has_more: bool,
    #[props(default)] loading_more: bool,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
    #[props(default)] empty_message: String,
    #[props(default)] class: String,
) -> Element {
    let selectable = on_toggle_select.is_some() || on_toggle_row.is_some();
    let effective_sort = sort.or_else(|| {
        sort_field.map(|column_id| SortSpec {
            column_id,
            direction: if sort_descending {
                SortDirection::Descending
            } else {
                SortDirection::Ascending
            },
        })
    });
    let visible_cols = DataTableQuery::visible_columns(&columns, &hidden_columns);
    let visible = DataTableQuery {
        filter,
        sort: effective_sort.clone(),
    }
    .visible_indices(&columns, &rows);
    let total_visible = visible.len();
    let selected_visible_count = visible
        .iter()
        .filter(|&&idx| {
            rows.get(idx)
                .is_some_and(|row| selected_ids.iter().any(|id| id == &row.id))
        })
        .count();
    let all_selected = total_visible > 0 && selected_visible_count == total_visible;
    let some_selected = selected_visible_count > 0 && selected_visible_count < total_visible;
    let empty_text = if empty_message.is_empty() {
        translate("data-table-empty")
    } else {
        empty_message
    };
    let aria_colcount = visible_cols.len() + usize::from(selectable);
    let header = rsx! {
        DataTableHeader {
            all_columns: columns.clone(),
            visible_columns: visible_cols.clone(),
            hidden_columns: hidden_columns.clone(),
            sort: effective_sort,
            selectable,
            all_selected,
            some_selected,
            on_sort_change,
            on_toggle_column,
            on_toggle_all,
        }
    };

    if loading {
        return rsx! {
            div {
                role: "table",
                aria_colcount: "{aria_colcount}",
                "data-vmux-data-table": "loading",
                class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle", class.as_str()]),
                {header}
                div { class: "space-y-2 p-3",
                    for index in 0..5 {
                        Skeleton { key: "dt-skeleton-{index}", class: "h-7 w-full" }
                    }
                }
            }
        };
    }

    let empty_slot = rsx! {
        div { class: "flex items-center justify-center px-4 py-10 text-ui-xs text-muted-foreground",
            "{empty_text}"
        }
    };

    if !virtualized {
        let scroll_style = format!("max-height: {viewport_height}px;");
        return rsx! {
            div {
                role: "table",
                aria_rowcount: "{total_visible + 1}",
                aria_colcount: "{aria_colcount}",
                "data-vmux-data-table": "",
                "data-vmux-data-table-rows": "{total_visible}",
                "data-vmux-data-table-virtualized": "false",
                class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle", class.as_str()]),
                div {
                    class: "relative overflow-y-auto overscroll-contain",
                    style: "{scroll_style}",
                    div { class: "sticky top-0 z-10", {header} }
                    if total_visible == 0 {
                        {empty_slot}
                    } else {
                        div { role: "rowgroup",
                            for (position, row_idx) in visible.into_iter().enumerate() {
                                if let Some(row) = rows.get(row_idx) {
                                    DataTableRowView {
                                        key: "dt-row-{row.id}",
                                        row: row.clone(),
                                        row_index: position + 2,
                                        height: row_height,
                                        columns: visible_cols.clone(),
                                        selectable,
                                        selected: selected_ids.iter().any(|id| id == &row.id),
                                        on_toggle_select,
                                        on_toggle_row,
                                        on_row_click,
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };
    }

    rsx! {
        div {
            role: "table",
            aria_rowcount: "{total_visible + 1}",
            aria_colcount: "{aria_colcount}",
            "data-vmux-data-table": "",
            "data-vmux-data-table-rows": "{total_visible}",
            "data-vmux-data-table-virtualized": "true",
            class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle", class.as_str()]),
            VirtualList {
                item_count: total_visible,
                item_height: row_height,
                viewport_height,
                overscan,
                has_more,
                loading_more,
                on_load_more,
                role: "rowgroup".to_string(),
                header: Some(header),
                empty: Some(empty_slot),
                render_row: move |vrow: VirtualListRow| {
                    let Some(&row_idx) = visible.get(vrow.index) else {
                        return rsx! {};
                    };
                    let Some(row) = rows.get(row_idx) else {
                        return rsx! {};
                    };
                    let is_selected = selected_ids.iter().any(|id| id == &row.id);
                    rsx! {
                        DataTableRowView {
                            row: row.clone(),
                            row_index: vrow.index + 2,
                            height: vrow.height,
                            columns: visible_cols.clone(),
                            selectable,
                            selected: is_selected,
                            on_toggle_select,
                            on_toggle_row,
                            on_row_click,
                        }
                    }
                },
            }
        }
    }
}
