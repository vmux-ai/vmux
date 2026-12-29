use crate::cn::cn;
use crate::components::data_table::model::{
    DataTableAlign, DataTableColumn, DataTableRow, SortDirection, SortSpec,
};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[component]
pub(super) fn DataTableHeader(
    all_columns: Vec<DataTableColumn>,
    visible_columns: Vec<(usize, DataTableColumn)>,
    hidden_columns: Vec<String>,
    sort: Option<SortSpec>,
    selectable: bool,
    all_selected: bool,
    some_selected: bool,
    on_sort_change: Option<EventHandler<Option<SortSpec>>>,
    on_toggle_column: Option<EventHandler<String>>,
    on_toggle_all: Option<EventHandler<bool>>,
) -> Element {
    let aria_checked = if all_selected {
        "true"
    } else if some_selected {
        "mixed"
    } else {
        "false"
    };
    let select_label = translate("data-table-select-row");

    rsx! {
        div { role: "rowgroup", "data-vmux-data-table-header": "",
            if let Some(toggle_handler) = on_toggle_column {
                div {
                    "data-vmux-column-visibility": "",
                    class: "flex flex-wrap items-center gap-1.5 border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs backdrop-blur-xs",
                    span { class: "inline-flex items-center text-muted-foreground",
                        LineIconView {
                            icon: LineIcon::Columns3,
                            class: "size-3.5".to_string(),
                        }
                    }
                    for column in all_columns {
                        {
                            let col_id = column.id.clone();
                            let is_visible = !column.hidden
                                && !hidden_columns.iter().any(|id| id == &column.id);
                            let chip_class = if is_visible {
                                "cursor-pointer rounded-md bg-primary-subtle px-2 py-0.5 text-[11px] font-medium text-primary transition-colors hover:bg-surface-hover"
                            } else {
                                "cursor-pointer rounded-md bg-surface-subtle px-2 py-0.5 text-[11px] text-muted-foreground opacity-65 transition-opacity hover:opacity-100"
                            };
                            rsx! {
                                button {
                                    key: "toggle-col-{column.id}",
                                    r#type: "button",
                                    aria_pressed: is_visible,
                                    "data-vmux-column-toggle": "{column.id}",
                                    class: chip_class,
                                    onclick: move |_| toggle_handler.call(col_id.clone()),
                                    "{column.label}"
                                }
                            }
                        }
                    }
                }
            }
            div {
                role: "row",
                aria_rowindex: "1",
                class: "flex items-center border-b border-border-subtle bg-card/95 px-3 py-2 text-ui-xs font-medium text-muted-foreground backdrop-blur-xs",
                if selectable {
                    div {
                        role: "columnheader",
                        class: "flex w-8 shrink-0 items-center",
                        if let Some(toggle_all) = on_toggle_all {
                            input {
                                r#type: "checkbox",
                                checked: all_selected,
                                aria_checked,
                                aria_label: "{select_label}",
                                "data-vmux-select-all": "",
                                class: "size-3.5 cursor-pointer rounded accent-primary",
                                onchange: move |_| toggle_all.call(!all_selected),
                            }
                        }
                    }
                }
                for (_, column) in visible_columns {
                    {
                        let col_id = column.id.clone();
                        let active_dir = sort
                            .as_ref()
                            .filter(|spec| spec.column_id == col_id)
                            .map(|spec| spec.direction);
                        let aria_sort = match active_dir {
                            Some(SortDirection::Ascending) => "ascending",
                            Some(SortDirection::Descending) => "descending",
                            None => "none",
                        };
                        let indicator = match active_dir {
                            Some(SortDirection::Ascending) => "↑",
                            Some(SortDirection::Descending) => "↓",
                            None => "",
                        };
                        let (justify_class, text_class) = match column.align {
                            DataTableAlign::Left => ("justify-start", "text-left"),
                            DataTableAlign::Center => ("justify-center", "text-center"),
                            DataTableAlign::Right => ("justify-end", "text-right"),
                        };
                        let current_sort = sort.clone();
                        rsx! {
                            div {
                                key: "col-{column.id}",
                                role: "columnheader",
                                aria_sort,
                                class: cn([
                                    "flex items-center truncate pr-2",
                                    justify_class,
                                    text_class,
                                    column.width_class.as_str(),
                                ]),
                                if column.sortable && on_sort_change.is_some() {
                                    button {
                                        r#type: "button",
                                        "data-vmux-sort-col": "{column.id}",
                                        class: "inline-flex max-w-full cursor-pointer items-center gap-1 transition-colors hover:text-foreground",
                                        onclick: move |_| {
                                            if let Some(handler) = on_sort_change {
                                                let next = match current_sort.as_ref() {
                                                    Some(spec) if spec.column_id == col_id => {
                                                        match spec.direction {
                                                            SortDirection::Ascending => Some(SortSpec {
                                                                column_id: col_id.clone(),
                                                                direction: SortDirection::Descending,
                                                            }),
                                                            SortDirection::Descending => None,
                                                        }
                                                    }
                                                    _ => Some(SortSpec {
                                                        column_id: col_id.clone(),
                                                        direction: SortDirection::Ascending,
                                                    }),
                                                };
                                                handler.call(next);
                                            }
                                        },
                                        span { class: "truncate", "{column.label}" }
                                        if !indicator.is_empty() {
                                            span { class: "shrink-0 text-[10px]", "{indicator}" }
                                        }
                                    }
                                } else {
                                    span { class: "truncate", "{column.label}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn DataTableRowView(
    row: DataTableRow,
    row_index: usize,
    height: f64,
    columns: Vec<(usize, DataTableColumn)>,
    selectable: bool,
    selected: bool,
    on_toggle_row: Option<EventHandler<String>>,
    on_row_click: Option<EventHandler<String>>,
) -> Element {
    let row_id = row.id.clone();
    let click_id = row.id.clone();
    let select_label = translate("data-table-select-row");
    rsx! {
        div {
            role: "row",
            aria_rowindex: "{row_index}",
            aria_selected: selected,
            "data-vmux-data-table-row": "{row.id}",
            style: "height: {height}px;",
            class: if selected {
                "flex items-center border-b border-border-subtle bg-primary-subtle px-3 text-ui-xs text-foreground"
            } else {
                "flex items-center border-b border-border-subtle px-3 text-ui-xs text-foreground transition-colors hover:bg-surface-subtle"
            },
            onclick: move |_| {
                if let Some(handler) = on_row_click {
                    handler.call(click_id.clone());
                }
            },
            if selectable {
                div {
                    role: "cell",
                    class: "flex w-8 shrink-0 items-center",
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    input {
                        r#type: "checkbox",
                        checked: selected,
                        aria_label: "{select_label}",
                        "data-vmux-select-row": "{row.id}",
                        class: "size-3.5 cursor-pointer rounded accent-primary",
                        onchange: move |_| {
                            if let Some(handler) = on_toggle_row {
                                handler.call(row_id.clone());
                            }
                        },
                    }
                }
            }
            for (col_idx, column) in columns {
                div {
                    key: "{row.id}-{column.id}",
                    role: "cell",
                    class: cn([
                        "truncate pr-2",
                        match column.align {
                            DataTableAlign::Left => "text-left",
                            DataTableAlign::Center => "text-center",
                            DataTableAlign::Right => "text-right",
                        },
                        column.width_class.as_str(),
                    ]),
                    "{row.cells.get(col_idx).map(String::as_str).unwrap_or_default()}"
                }
            }
        }
    }
}
