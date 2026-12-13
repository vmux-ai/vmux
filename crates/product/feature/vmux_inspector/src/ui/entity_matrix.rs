use std::collections::{HashMap, HashSet};

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::EntitySummaryRow;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::{InspectorFilterRequest, InspectorSelectEntityRequest};

const MAX_MATRIX_COLUMNS: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MatrixColumn {
    pub(super) name: String,
    pub(super) count: usize,
    pub(super) filtered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EntityMatrix {
    pub(super) columns: Vec<MatrixColumn>,
    pub(super) hidden_column_count: usize,
}

impl EntityMatrix {
    pub(super) fn build(entities: &[EntitySummaryRow], active_component: &str) -> Self {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for row in entities {
            let unique: HashSet<&str> = row.components.iter().map(String::as_str).collect();
            for comp in unique {
                *counts.entry(comp).or_default() += 1;
            }
        }
        let active = active_component.trim();
        let mut sorted: Vec<(&str, usize)> = counts.into_iter().collect();
        sorted.sort_by(|(a_name, a_count), (b_name, b_count)| {
            let a_active = !active.is_empty() && a_name.eq_ignore_ascii_case(active);
            let b_active = !active.is_empty() && b_name.eq_ignore_ascii_case(active);
            b_active
                .cmp(&a_active)
                .then_with(|| b_count.cmp(a_count))
                .then_with(|| a_name.cmp(b_name))
        });
        let hidden_column_count = sorted.len().saturating_sub(MAX_MATRIX_COLUMNS);
        let columns = sorted
            .into_iter()
            .take(MAX_MATRIX_COLUMNS)
            .map(|(name, count)| MatrixColumn {
                filtered: !active.is_empty() && name.eq_ignore_ascii_case(active),
                name: name.to_string(),
                count,
            })
            .collect();
        Self {
            columns,
            hidden_column_count,
        }
    }
}

#[component]
pub(super) fn EntityMatrixTable(
    entities: Vec<EntitySummaryRow>,
    selected_entity: Option<u64>,
    search: String,
    component_filter: String,
    plugin_owner: String,
) -> Element {
    let matrix = EntityMatrix::build(&entities, &component_filter);
    let col_names: Vec<String> = matrix.columns.iter().map(|c| c.name.clone()).collect();

    rsx! {
        div { class: "max-h-[68vh] overflow-auto rounded-xl border border-border/60 bg-card/40",
            table { class: "w-max min-w-full border-collapse text-left text-xs",
                thead { class: "sticky top-0 z-20 bg-card/95 backdrop-blur-sm",
                    tr { class: "border-b border-border/60",
                        th { class: "sticky left-0 z-30 min-w-[8.5rem] max-w-[11rem] border-r border-border/50 bg-card/95 px-3 py-2 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground",
                            div { class: "flex items-center justify-between gap-2",
                                span { {translate("inspector-mutation-entity")} }
                                span { class: "font-mono tabular-nums text-muted-foreground/70",
                                    "{entities.len()}"
                                }
                            }
                        }
                        for col in matrix.columns {
                            {
                                let comp = col.name.clone();
                                let next_filter = if col.filtered {
                                    String::new()
                                } else {
                                    col.name.clone()
                                };
                                let s = search.clone();
                                let owner = plugin_owner.clone();
                                let btn_class = if col.filtered {
                                    "inline-flex max-w-[8.5rem] items-center gap-1 rounded bg-foreground px-1.5 py-0.5 font-mono text-[10px] font-medium text-background"
                                } else {
                                    "inline-flex max-w-[8.5rem] items-center gap-1 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground"
                                };
                                rsx! {
                                    th {
                                        key: "{col.name}",
                                        class: "border-r border-border/30 px-1.5 py-2 text-center align-middle last:border-r-0",
                                        button {
                                            r#type: "button",
                                            title: "{comp} ({col.count})",
                                            class: "{btn_class}",
                                            onclick: move |_| {
                                                let _ = send(&InspectorFilterRequest {
                                                    search: s.clone(),
                                                    component_filter: next_filter.clone(),
                                                    plugin_owner: owner.clone(),
                                                    offset: 0,
                                                });
                                            },
                                            span { class: "truncate", "{col.name}" }
                                            span { class: "shrink-0 text-[9px] tabular-nums opacity-65", "{col.count}" }
                                        }
                                    }
                                }
                            }
                        }
                        if matrix.hidden_column_count > 0 {
                            th { class: "px-2 py-2 text-center font-mono text-[10px] font-medium text-muted-foreground/70",
                                "+{matrix.hidden_column_count}"
                            }
                        }
                    }
                }
                tbody { class: "divide-y divide-border/35",
                    for row in entities {
                        {
                            let entity_bits = row.entity;
                            let is_selected = selected_entity == Some(entity_bits);
                            rsx! {
                                EntityMatrixRow {
                                    key: "{entity_bits}",
                                    row,
                                    columns: col_names.clone(),
                                    hidden_columns: matrix.hidden_column_count > 0,
                                    selected: is_selected,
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
fn EntityMatrixRow(
    row: EntitySummaryRow,
    columns: Vec<String>,
    hidden_columns: bool,
    selected: bool,
) -> Element {
    let entity_bits = row.entity;
    let present: HashSet<&str> = row.components.iter().map(String::as_str).collect();
    let visible_present = columns
        .iter()
        .filter(|col| present.contains(col.as_str()))
        .count();
    let extra = usize::try_from(row.component_count)
        .unwrap_or(present.len())
        .saturating_sub(visible_present);
    let row_class = if selected {
        "cursor-pointer bg-foreground/[0.08] transition-colors"
    } else {
        "cursor-pointer transition-colors hover:bg-foreground/[0.04]"
    };
    let sticky_bg = if selected {
        "bg-card"
    } else {
        "bg-background/95 group-hover:bg-card"
    };

    rsx! {
        tr {
            class: "group {row_class}",
            onclick: move |_| {
                let _ = send(&InspectorSelectEntityRequest {
                    entity: Some(entity_bits),
                });
            },
            td { class: "sticky left-0 z-10 min-w-[8.5rem] max-w-[11rem] border-r border-border/50 px-3 py-1.5 {sticky_bg}",
                div { class: "flex items-center justify-between gap-2",
                    span { class: "truncate text-xs font-medium text-foreground", "{row.name}" }
                    span { class: "shrink-0 rounded bg-foreground/[0.05] px-1 py-0.5 font-mono text-[9px] tabular-nums text-muted-foreground",
                        "{row.component_count}"
                    }
                }
            }
            for col in columns.iter() {
                {
                    let has_comp = present.contains(col.as_str());
                    let cell_title = if has_comp {
                        format!("{} · {col}", row.name)
                    } else {
                        String::new()
                    };
                    rsx! {
                        td {
                            key: "{col}",
                            title: "{cell_title}",
                            class: "border-r border-border/25 px-2 py-1.5 text-center last:border-r-0",
                            if has_comp {
                                span {
                                    class: if selected {
                                        "inline-block h-2.5 w-2.5 rounded-full bg-emerald-500"
                                    } else {
                                        "inline-block h-2 w-2 rounded-full bg-foreground/75"
                                    }
                                }
                            } else {
                                span { class: "inline-block h-1 w-1 rounded-full bg-foreground/[0.09]" }
                            }
                        }
                    }
                }
            }
            if hidden_columns {
                td { class: "px-2 py-1.5 text-center font-mono text-[10px] tabular-nums text-muted-foreground",
                    if extra > 0 {
                        "+{extra}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn builds_entity_by_component_matrix_ordered_by_frequency_and_active_filter() {
        let entities = vec![
            EntitySummaryRow {
                entity: 1,
                name: "Tab 1".into(),
                component_count: 3,
                components: vec!["Name".into(), "Tab".into(), "Active".into()],
                parent: None,
                child_count: 1,
            },
            EntitySummaryRow {
                entity: 2,
                name: "Pane 1".into(),
                component_count: 2,
                components: vec!["Name".into(), "Pane".into()],
                parent: Some(1),
                child_count: 0,
            },
        ];
        let matrix = EntityMatrix::build(&entities, "Pane");
        let names: Vec<&str> = matrix.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Pane", "Name", "Active", "Tab"]);
        assert!(matrix.columns[0].filtered);

        let mut dom = VirtualDom::new_with_props(
            EntityMatrixTable,
            EntityMatrixTableProps {
                entities,
                selected_entity: Some(1),
                search: String::new(),
                component_filter: "Pane".into(),
                plugin_owner: String::new(),
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<table"), "{html}");
        assert!(html.contains("Tab 1"), "{html}");
        assert!(html.contains("Pane 1"), "{html}");
        assert!(html.contains("Tab 1 · Active"), "{html}");
    }
}
