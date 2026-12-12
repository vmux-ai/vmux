use crate::cn::cn;
use crate::components::skeleton::Skeleton;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub column_id: String,
    pub direction: SortDirection,
}

impl SortSpec {
    pub fn toggle(current: Option<&Self>, column_id: &str) -> Option<Self> {
        match current {
            Some(spec) if spec.column_id == column_id => match spec.direction {
                SortDirection::Ascending => Some(Self {
                    column_id: column_id.to_string(),
                    direction: SortDirection::Descending,
                }),
                SortDirection::Descending => None,
            },
            _ => Some(Self {
                column_id: column_id.to_string(),
                direction: SortDirection::Ascending,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTableColumn {
    pub id: String,
    pub label: String,
    pub sortable: bool,
    pub width_class: String,
}

impl DataTableColumn {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            sortable: false,
            width_class: "flex-1 min-w-0".to_string(),
        }
    }

    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    pub fn width(mut self, width_class: impl Into<String>) -> Self {
        self.width_class = width_class.into();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTableRow {
    pub id: String,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataTableQuery {
    pub filter: String,
    pub sort: Option<SortSpec>,
}

impl DataTableQuery {
    pub fn visible_indices(
        &self,
        columns: &[DataTableColumn],
        rows: &[DataTableRow],
    ) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        let mut indices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                needle.is_empty()
                    || row
                        .cells
                        .iter()
                        .any(|cell| cell.to_lowercase().contains(&needle))
            })
            .map(|(index, _)| index)
            .collect();

        if let Some(spec) = &self.sort
            && let Some(col_idx) = columns.iter().position(|col| col.id == spec.column_id)
        {
            indices.sort_by(|&a, &b| {
                let left = rows
                    .get(a)
                    .and_then(|row| row.cells.get(col_idx))
                    .map(String::as_str)
                    .unwrap_or("");
                let right = rows
                    .get(b)
                    .and_then(|row| row.cells.get(col_idx))
                    .map(String::as_str)
                    .unwrap_or("");
                let left_num = left.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let right_num = right.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let ord = match (left_num, right_num) {
                    (Some(l), Some(r)) => l.total_cmp(&r),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => left.cmp(right),
                };
                match spec.direction {
                    SortDirection::Ascending => ord,
                    SortDirection::Descending => ord.reverse(),
                }
            });
        }
        indices
    }
}

#[component]
pub fn DataTable(
    columns: Vec<DataTableColumn>,
    rows: Vec<DataTableRow>,
    #[props(default)] sort: Option<SortSpec>,
    #[props(default)] on_sort_change: Option<EventHandler<Option<SortSpec>>>,
    #[props(default)] filter: String,
    #[props(default)] selected_ids: Vec<String>,
    #[props(default)] on_toggle_select: Option<EventHandler<String>>,
    #[props(default)] on_row_click: Option<EventHandler<String>>,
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
    let selectable = on_toggle_select.is_some();
    let visible = DataTableQuery {
        filter,
        sort: sort.clone(),
    }
    .visible_indices(&columns, &rows);
    let empty_text = if empty_message.is_empty() {
        translate("data-table-empty")
    } else {
        empty_message
    };

    let header_columns = columns.clone();
    let header_sort = sort.clone();
    let header = rsx! {
        div {
            role: "row",
            class: "flex items-center border-b border-border-subtle bg-card/95 px-3 py-2 text-ui-xs font-medium text-muted-foreground backdrop-blur-xs",
            if selectable {
                div { class: "w-8 shrink-0" }
            }
            for column in header_columns {
                {
                    let col_id = column.id.clone();
                    let active_dir = header_sort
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
                    let current_sort = header_sort.clone();
                    rsx! {
                        div {
                            key: "col-{column.id}",
                            role: "columnheader",
                            aria_sort,
                            class: cn(["truncate pr-2", column.width_class.as_str()]),
                            if column.sortable && on_sort_change.is_some() {
                                button {
                                    r#type: "button",
                                    class: "inline-flex max-w-full cursor-pointer items-center gap-1 text-left transition-colors hover:text-foreground",
                                    onclick: move |_| {
                                        if let Some(handler) = on_sort_change {
                                            handler.call(SortSpec::toggle(current_sort.as_ref(), &col_id));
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
    };

    if loading {
        return rsx! {
            div {
                role: "table",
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

    let row_columns = columns;
    let total_visible = visible.len();
    let empty_slot = rsx! {
        div { class: "flex items-center justify-center px-4 py-10 text-ui-xs text-muted-foreground",
            "{empty_text}"
        }
    };

    rsx! {
        div {
            role: "table",
            "data-vmux-data-table": "",
            "data-vmux-data-table-rows": "{total_visible}",
            class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle", class.as_str()]),
            VirtualList {
                item_count: total_visible,
                item_height: row_height,
                viewport_height,
                overscan,
                has_more,
                loading_more,
                on_load_more,
                header: Some(header),
                empty: Some(empty_slot),
                render_row: move |vrow: VirtualListRow| {
                    let Some(&row_idx) = visible.get(vrow.index) else {
                        return rsx! {};
                    };
                    let Some(row) = rows.get(row_idx) else {
                        return rsx! {};
                    };
                    let row_id = row.id.clone();
                    let click_id = row.id.clone();
                    let is_selected = selected_ids.iter().any(|id| id == &row.id);
                    rsx! {
                        div {
                            role: "row",
                            aria_selected: is_selected,
                            style: "height: {vrow.height}px;",
                            class: if is_selected {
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
                                    class: "flex w-8 shrink-0 items-center",
                                    onclick: move |event: MouseEvent| event.stop_propagation(),
                                    input {
                                        r#type: "checkbox",
                                        checked: is_selected,
                                        aria_label: translate("data-table-select-row"),
                                        class: "size-3.5 cursor-pointer rounded accent-primary",
                                        onchange: move |_| {
                                            if let Some(handler) = on_toggle_select {
                                                handler.call(row_id.clone());
                                            }
                                        },
                                    }
                                }
                            }
                            for (col_idx, column) in row_columns.iter().enumerate() {
                                div {
                                    key: "{row.id}-{column.id}",
                                    role: "cell",
                                    class: cn(["truncate pr-2", column.width_class.as_str()]),
                                    "{row.cells.get(col_idx).map(String::as_str).unwrap_or_default()}"
                                }
                            }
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

    #[test]
    fn sort_spec_cycles_ascending_descending_none_and_resets_on_column_switch() {
        let first = SortSpec::toggle(None, "name");
        assert_eq!(
            first,
            Some(SortSpec {
                column_id: "name".into(),
                direction: SortDirection::Ascending,
            })
        );
        let second = SortSpec::toggle(first.as_ref(), "name");
        assert_eq!(
            second,
            Some(SortSpec {
                column_id: "name".into(),
                direction: SortDirection::Descending,
            })
        );
        assert_eq!(SortSpec::toggle(second.as_ref(), "name"), None);
        assert_eq!(
            SortSpec::toggle(second.as_ref(), "status"),
            Some(SortSpec {
                column_id: "status".into(),
                direction: SortDirection::Ascending,
            })
        );
    }

    #[test]
    fn data_table_query_filters_case_insensitively_and_sorts_by_column() {
        let columns = vec![
            DataTableColumn::new("name", "Name").sortable(),
            DataTableColumn::new("tier", "Tier").sortable(),
        ];
        let rows = vec![
            DataTableRow {
                id: "1".into(),
                cells: vec!["vmux_ui".into(), "sdk".into()],
            },
            DataTableRow {
                id: "2".into(),
                cells: vec!["vmux_query".into(), "sdk".into()],
            },
            DataTableRow {
                id: "3".into(),
                cells: vec!["vmux_desktop".into(), "product".into()],
            },
        ];

        let query = DataTableQuery {
            filter: "SDK".into(),
            sort: Some(SortSpec {
                column_id: "name".into(),
                direction: SortDirection::Descending,
            }),
        };
        assert_eq!(query.visible_indices(&columns, &rows), vec![0, 1]);

        let asc = DataTableQuery {
            filter: String::new(),
            sort: Some(SortSpec {
                column_id: "name".into(),
                direction: SortDirection::Ascending,
            }),
        };
        assert_eq!(asc.visible_indices(&columns, &rows), vec![2, 1, 0]);
    }
}
