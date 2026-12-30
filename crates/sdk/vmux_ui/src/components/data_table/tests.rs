use super::*;
use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
use dioxus_html::{
    EventData, SerializedFormData, SerializedHtmlEventConverter, SerializedMouseData,
};

fn sample_columns() -> Vec<DataTableColumn> {
    vec![
        DataTableColumn {
            id: "name".into(),
            label: "Name".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "tier".into(),
            label: "Tier".into(),
            sortable: true,
            align: DataTableAlign::Center,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "count".into(),
            label: "Count".into(),
            sortable: true,
            align: DataTableAlign::Right,
            width_class: "w-24 shrink-0".into(),
            ..DataTableColumn::default()
        },
    ]
}

fn sample_rows() -> Vec<DataTableRow> {
    vec![
        DataTableRow {
            id: "1".into(),
            cells: vec!["vmux_ui".into(), "sdk".into(), "12".into()],
        },
        DataTableRow {
            id: "2".into(),
            cells: vec!["vmux_query".into(), "sdk".into(), "4".into()],
        },
        DataTableRow {
            id: "3".into(),
            cells: vec!["vmux_desktop".into(), "product".into(), "100".into()],
        },
    ]
}

#[component]
fn SortCycleFixture() -> Element {
    let mut sort = use_signal(|| None::<SortSpec>);
    let state = match sort() {
        Some(spec) => format!("{}:{:?}", spec.column_id, spec.direction),
        None => "none".to_string(),
    };
    rsx! {
        DataTable {
            columns: sample_columns(),
            rows: sample_rows(),
            sort: sort(),
            virtualized: false,
            on_sort_change: move |next| sort.set(next),
        }
        div { "state={state}" }
    }
}

#[test]
fn sort_spec_cycles_ascending_descending_none_and_resets_on_column_switch() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(SortCycleFixture);
    let rendered = dom.rebuild_to_vec();
    let find_sort = |col: &str| {
        rendered.edits.iter().find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "data-vmux-sort-col",
                value: AttributeValue::Text(text),
                id,
                ..
            } if text == col => Some(*id),
            _ => None,
        })
    };
    let name_btn = find_sort("name").expect("name sort button");
    let count_btn = find_sort("count").expect("count sort button");
    let click = || {
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        )
    };

    dom.runtime().handle_event("click", click(), name_btn);
    dom.render_immediate_to_vec();
    assert!(dioxus_ssr::render(&dom).contains("state=name:Ascending"));

    dom.runtime().handle_event("click", click(), name_btn);
    dom.render_immediate_to_vec();
    assert!(dioxus_ssr::render(&dom).contains("state=name:Descending"));

    dom.runtime().handle_event("click", click(), count_btn);
    dom.render_immediate_to_vec();
    assert!(dioxus_ssr::render(&dom).contains("state=count:Ascending"));

    dom.runtime().handle_event("click", click(), count_btn);
    dom.render_immediate_to_vec();
    assert!(dioxus_ssr::render(&dom).contains("state=count:Descending"));

    dom.runtime().handle_event("click", click(), count_btn);
    dom.render_immediate_to_vec();
    assert!(dioxus_ssr::render(&dom).contains("state=none"));
}

#[component]
fn FilteredSortedFixture(filter: String, sort: Option<SortSpec>) -> Element {
    rsx! {
        DataTable {
            columns: sample_columns(),
            rows: sample_rows(),
            filter,
            sort,
            virtualized: false,
        }
    }
}

#[test]
fn data_table_query_filters_case_insensitively_and_sorts_numerically() {
    let mut filtered_dom = VirtualDom::new_with_props(
        FilteredSortedFixture,
        FilteredSortedFixtureProps {
            filter: "SDK".into(),
            sort: Some(SortSpec {
                column_id: "name".into(),
                direction: SortDirection::Descending,
            }),
        },
    );
    filtered_dom.rebuild_in_place();
    let filtered_html = dioxus_ssr::render(&filtered_dom);
    let pos_ui = filtered_html.find("vmux_ui").expect("vmux_ui");
    let pos_query = filtered_html.find("vmux_query").expect("vmux_query");
    assert!(pos_ui < pos_query, "{filtered_html}");
    assert!(!filtered_html.contains("vmux_desktop"), "{filtered_html}");

    let mut numeric_dom = VirtualDom::new_with_props(
        FilteredSortedFixture,
        FilteredSortedFixtureProps {
            filter: String::new(),
            sort: Some(SortSpec {
                column_id: "count".into(),
                direction: SortDirection::Ascending,
            }),
        },
    );
    numeric_dom.rebuild_in_place();
    let numeric_html = dioxus_ssr::render(&numeric_dom);
    let row2 = numeric_html
        .find("data-vmux-data-table-row=\"2\"")
        .expect("row 2");
    let row1 = numeric_html
        .find("data-vmux-data-table-row=\"1\"")
        .expect("row 1");
    let row3 = numeric_html
        .find("data-vmux-data-table-row=\"3\"")
        .expect("row 3");
    assert!(row2 < row1 && row1 < row3, "{numeric_html}");
}

#[component]
fn HiddenColumnsFixture() -> Element {
    let mut columns = sample_columns();
    columns[0].hidden = true;
    rsx! {
        DataTable {
            columns,
            rows: sample_rows(),
            hidden_columns: vec!["tier".to_string()],
            virtualized: false,
        }
    }
}

#[test]
fn visible_columns_preserves_original_cell_indices_when_hiding_columns() {
    let mut dom = VirtualDom::new(HiddenColumnsFixture);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains(">Count<"), "{html}");
    assert!(html.contains(">12<"), "{html}");
    assert!(html.contains(">100<"), "{html}");
    assert!(!html.contains(">Name<"), "{html}");
    assert!(!html.contains(">Tier<"), "{html}");
    assert!(!html.contains(">vmux_ui<"), "{html}");
    assert!(!html.contains(">sdk<"), "{html}");
}

#[component]
fn InteractiveTableFixture() -> Element {
    let mut last_sort = use_signal(String::new);
    let mut last_col = use_signal(String::new);
    let mut last_row = use_signal(String::new);
    rsx! {
        DataTable {
            columns: sample_columns(),
            rows: sample_rows(),
            sort: Some(SortSpec {
                column_id: "count".to_string(),
                direction: SortDirection::Descending,
            }),
            hidden_columns: vec!["tier".to_string()],
            selected_ids: vec!["1".to_string()],
            virtualized: false,
            on_sort_change: move |next: Option<SortSpec>| {
                let text = next.map_or_else(|| "none".to_string(), |s| s.column_id);
                last_sort.set(text);
            },
            on_toggle_column: move |col| last_col.set(col),
            on_toggle_row: move |row| last_row.set(row),
            on_toggle_all: move |_| {},
        }
        div { "sort={last_sort} toggled_col={last_col} toggled_row={last_row}" }
    }
}

#[test]
fn data_table_renders_aria_roles_sort_column_visibility_and_multiselect() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(InteractiveTableFixture);
    let rendered = dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("role=\"table\""), "{html}");
    assert!(html.contains("role=\"columnheader\""), "{html}");
    assert!(html.contains("aria-sort=\"descending\""), "{html}");
    assert!(html.contains("data-vmux-column-visibility"), "{html}");
    assert!(html.contains("data-vmux-column-toggle=\"tier\""), "{html}");
    assert!(html.contains("data-vmux-select-all"), "{html}");
    assert!(html.contains("aria-checked=\"mixed\""), "{html}");
    assert!(html.contains("data-vmux-select-row=\"1\""), "{html}");
    assert!(html.contains("text-right"), "{html}");
    assert!(html.contains("100"), "{html}");
    assert!(!html.contains(">product<"), "{html}");

    let find_attr = |attr_name: &str, expected: &str| {
        rendered.edits.iter().find_map(|edit| match edit {
            Mutation::SetAttribute {
                name,
                value: AttributeValue::Text(text),
                id,
                ..
            } if *name == attr_name && text == expected => Some(*id),
            _ => None,
        })
    };
    let sort_btn = find_attr("data-vmux-sort-col", "name").expect("sort column button");
    let col_btn = find_attr("data-vmux-column-toggle", "tier").expect("column toggle button");
    let row_checkbox = find_attr("data-vmux-select-row", "2").expect("row select checkbox");
    let click = || {
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        )
    };
    let change = || {
        Event::new(
            EventData::Form(SerializedFormData::new(String::new(), Vec::new())).into_any(),
            true,
        )
    };
    dom.runtime().handle_event("click", click(), sort_btn);
    dom.runtime().handle_event("click", click(), col_btn);
    dom.runtime().handle_event("change", change(), row_checkbox);
    dom.render_immediate_to_vec();
    let updated = dioxus_ssr::render(&dom);
    assert!(
        updated.contains("sort=name toggled_col=tier toggled_row=2"),
        "{updated}"
    );
}

#[component]
fn LargeVirtualizedTableFixture() -> Element {
    let rows: Vec<DataTableRow> = (0..10_000)
        .map(|idx| DataTableRow {
            id: format!("row-{idx}"),
            cells: vec![format!("item_{idx:05}"), "sdk".into(), idx.to_string()],
        })
        .collect();
    rsx! {
        DataTable {
            columns: sample_columns(),
            rows,
            row_height: 36.0,
            viewport_height: 360.0,
            overscan: 2,
            virtualized: true,
        }
    }
}

#[test]
fn data_table_virtualizes_ten_thousand_rows_to_bounded_dom() {
    let mut dom = VirtualDom::new(LargeVirtualizedTableFixture);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("data-vmux-data-table-rows=\"10000\""),
        "{html}"
    );
    assert!(
        html.contains("data-vmux-data-table-virtualized=\"true\""),
        "{html}"
    );
    let rendered_rows = html.matches("data-vmux-data-table-row=\"").count();
    assert!(
        rendered_rows > 0 && rendered_rows < 30,
        "expected O(viewport) DOM rows on 10k items, got {rendered_rows}"
    );
}
