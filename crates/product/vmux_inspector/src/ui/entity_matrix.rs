use std::collections::{HashMap, HashSet};

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::EntitySummaryRow;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::i18n::translate;

const MAX_MATRIX_COLUMNS: usize = 28;
const ENTITY_ROW_HEIGHT: f64 = 34.0;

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

impl From<(&[EntitySummaryRow], &str)> for EntityMatrix {
    fn from((entities, active_component): (&[EntitySummaryRow], &str)) -> Self {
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
    #[props(default)] has_more: bool,
    #[props(default)] loading_more: bool,
    #[props(default = 480.0)] viewport_height: f64,
    #[props(default)] on_filter: Option<EventHandler<(String, String, String, u32)>>,
    #[props(default)] on_select_entity: Option<EventHandler<Option<u64>>>,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
) -> Element {
    let matrix = EntityMatrix::from((entities.as_slice(), component_filter.as_str()));
    let col_names: Vec<String> = matrix.columns.iter().map(|c| c.name.clone()).collect();
    let entity_count = entities.len();
    let hidden_columns = matrix.hidden_column_count > 0;
    let pinned_indices = selected_entity
        .and_then(|bits| entities.iter().position(|row| row.entity == bits))
        .into_iter()
        .collect::<Vec<_>>();
    let header = rsx! {
        EntityMatrixHeader {
            entity_count,
            columns: matrix.columns,
            hidden_column_count: matrix.hidden_column_count,
            search,
            plugin_owner,
            on_filter,
        }
    };

    rsx! {
        div { class: "overflow-x-auto rounded-xl border border-border/60 bg-card/40",
            VirtualList {
                item_count: entity_count,
                item_height: ENTITY_ROW_HEIGHT,
                viewport_height,
                overscan: 6,
                pinned_indices,
                scroll_align: VirtualScrollAlign::Auto,
                has_more,
                loading_more,
                skeleton_tail_count: 3,
                role: "grid".to_string(),
                item_role: "row".to_string(),
                header: Some(header),
                class: "min-w-full w-max text-left text-xs",
                on_load_more: move |_| {
                    if let Some(handler) = on_load_more {
                        handler.call(());
                    }
                },
                render_row: move |vrow: VirtualListRow| {
                    let Some(row) = entities.get(vrow.index) else {
                        return rsx! {};
                    };
                    let is_selected = selected_entity == Some(row.entity);
                    rsx! {
                        EntityMatrixRow {
                            row: row.clone(),
                            columns: col_names.clone(),
                            hidden_columns,
                            selected: is_selected,
                            on_select_entity,
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn EntityMatrixHeader(
    entity_count: usize,
    columns: Vec<MatrixColumn>,
    hidden_column_count: usize,
    search: String,
    plugin_owner: String,
    on_filter: Option<EventHandler<(String, String, String, u32)>>,
) -> Element {
    rsx! {
        div {
            role: "row",
            class: "flex items-center border-b border-border/60 bg-card/95 backdrop-blur-sm",
            div {
                role: "columnheader",
                class: "sticky left-0 z-30 flex w-44 shrink-0 items-center justify-between gap-2 border-r border-border/50 bg-card/95 px-3 py-2 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground",
                span { {translate("inspector-mutation-entity")} }
                span { class: "font-mono tabular-nums text-muted-foreground/70", "{entity_count}" }
            }
            for col in columns {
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
                        "inline-flex max-w-[7.5rem] items-center gap-1 rounded bg-foreground px-1.5 py-0.5 font-mono text-[10px] font-medium text-background"
                    } else {
                        "inline-flex max-w-[7.5rem] items-center gap-1 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground"
                    };
                    rsx! {
                        div {
                            key: "{col.name}",
                            role: "columnheader",
                            class: "flex w-28 shrink-0 items-center justify-center border-r border-border/30 px-1.5 py-2 last:border-r-0",
                            button {
                                r#type: "button",
                                title: "{comp} ({col.count})",
                                class: "{btn_class}",
                                onclick: move |_| {
                                    if let Some(handler) = on_filter {
                                        handler.call((
                                            s.clone(),
                                            next_filter.clone(),
                                            owner.clone(),
                                            0,
                                        ));
                                    }
                                },
                                span { class: "truncate", "{col.name}" }
                                span { class: "shrink-0 text-[9px] tabular-nums opacity-65", "{col.count}" }
                            }
                        }
                    }
                }
            }
            if hidden_column_count > 0 {
                div {
                    role: "columnheader",
                    class: "w-14 shrink-0 px-2 py-2 text-center font-mono text-[10px] font-medium text-muted-foreground/70",
                    "+{hidden_column_count}"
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
    on_select_entity: Option<EventHandler<Option<u64>>>,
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
        div {
            class: "group flex h-[34px] items-center border-b border-border/35 {row_class}",
            onclick: move |_| {
                if let Some(handler) = on_select_entity {
                    handler.call(Some(entity_bits));
                }
            },
            div {
                role: "gridcell",
                class: "sticky left-0 z-10 flex h-full w-44 shrink-0 items-center justify-between gap-2 border-r border-border/50 px-3 {sticky_bg}",
                span { class: "truncate text-xs font-medium text-foreground", "{row.name}" }
                span { class: "shrink-0 rounded bg-foreground/[0.05] px-1 py-0.5 font-mono text-[9px] tabular-nums text-muted-foreground",
                    "{row.component_count}"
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
                        div {
                            key: "{col}",
                            role: "gridcell",
                            title: "{cell_title}",
                            class: "flex h-full w-28 shrink-0 items-center justify-center border-r border-border/25 px-2 last:border-r-0",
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
                div {
                    role: "gridcell",
                    class: "w-14 shrink-0 px-2 text-center font-mono text-[10px] tabular-nums text-muted-foreground",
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
        let matrix = EntityMatrix::from((entities.as_slice(), "Pane"));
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
                has_more: false,
                loading_more: false,
                viewport_height: 340.0,
                on_filter: None,
                on_select_entity: None,
                on_load_more: None,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"grid\""), "{html}");
        assert!(html.contains("data-vmux-virtual-list"), "{html}");
        assert!(html.contains("Tab 1"), "{html}");
        assert!(html.contains("Pane 1"), "{html}");
        assert!(html.contains("Tab 1 · Active"), "{html}");
    }

    #[test]
    fn entity_matrix_bounds_dom_for_ten_thousand_entities_with_pinned_selection() {
        let entities: Vec<EntitySummaryRow> = (0..10_000_u64)
            .map(|idx| EntitySummaryRow {
                entity: idx + 1,
                name: format!("Entity-{idx}"),
                component_count: 2,
                components: vec!["Name".into(), "Active".into()],
                parent: None,
                child_count: 0,
            })
            .collect();
        let mut dom = VirtualDom::new_with_props(
            EntityMatrixTable,
            EntityMatrixTableProps {
                entities,
                selected_entity: Some(7_501),
                search: String::new(),
                component_filter: String::new(),
                plugin_owner: String::new(),
                has_more: true,
                loading_more: true,
                viewport_height: 340.0,
                on_filter: None,
                on_select_entity: None,
                on_load_more: None,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        let mounted_rows = html.matches("data-vmux-virtual-index=").count();
        assert!(html.contains("data-vmux-virtual-total=\"10000\""), "{html}");
        assert!(
            mounted_rows > 0 && mounted_rows <= 24,
            "expected O(viewport + overscan) mounted rows for 10k entities, got {mounted_rows}"
        );
        assert!(html.contains("data-vmux-virtual-pinned=\"true\""), "{html}");
        assert!(html.contains("Entity-7500"), "{html}");
        assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
        assert!(!html.contains("Loading"), "{html}");
    }
}
