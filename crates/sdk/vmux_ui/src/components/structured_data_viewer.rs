use crate::clipboard::Clipboard;
use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::HostEffect;
use dioxus::prelude::*;
use std::fmt;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StructuredValue {
    #[default]
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<StructuredValue>),
    Object(Vec<(String, StructuredValue)>),
}

impl From<&serde_json::Value> for StructuredValue {
    fn from(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(flag) => Self::Bool(*flag),
            serde_json::Value::Number(num) => Self::Number(num.to_string()),
            serde_json::Value::String(text) => Self::String(text.clone()),
            serde_json::Value::Array(items) => Self::Array(items.iter().map(Self::from).collect()),
            serde_json::Value::Object(map) => Self::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Self::from(v)))
                    .collect(),
            ),
        }
    }
}

impl TryFrom<&str> for StructuredValue {
    type Error = serde_json::Error;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let parsed: serde_json::Value = serde_json::from_str(input)?;
        Ok(Self::from(&parsed))
    }
}

impl fmt::Display for StructuredValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(flag) => write!(f, "{flag}"),
            Self::Number(num) => f.write_str(num),
            Self::String(text) => match serde_json::to_string(text) {
                Ok(escaped) => f.write_str(&escaped),
                Err(_) => write!(f, "\"{text}\""),
            },
            Self::Array(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Self::Object(entries) => {
                f.write_str("{")?;
                for (index, (key, val)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    match serde_json::to_string(key) {
                        Ok(escaped) => write!(f, "{escaped}: {val}")?,
                        Err(_) => write!(f, "\"{key}\": {val}")?,
                    }
                }
                f.write_str("}")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuredTreeRow {
    pub path: String,
    pub segments: Vec<String>,
    pub key: String,
    pub depth: usize,
    pub value_type: &'static str,
    pub badge_class: &'static str,
    pub preview: String,
    pub copy_value: String,
    pub expandable: bool,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuredTree {
    pub root_label: String,
    pub value: StructuredValue,
}

#[component]
pub fn StructuredDataViewer(
    value: StructuredValue,
    #[props(default = "$".to_string())] root_label: String,
    #[props(default = 1)] default_expanded_depth: usize,
    #[props(default)] selected_path: Option<String>,
    #[props(default)] on_select_path: Option<EventHandler<String>>,
    #[props(default)] on_copy_path: Option<EventHandler<String>>,
    #[props(default)] on_copy_value: Option<EventHandler<String>>,
    #[props(default)] expand_all_label: String,
    #[props(default)] collapse_all_label: String,
    #[props(default)] copy_path_label: String,
    #[props(default)] copy_value_label: String,
    #[props(default)] class: String,
) -> Element {
    let collect_containers = |max_depth: Option<usize>| -> Vec<String> {
        let mut out = Vec::new();
        let mut stack: Vec<(&StructuredValue, String, usize)> =
            vec![(&value, root_label.clone(), 0)];
        while let Some((current, path, depth)) = stack.pop() {
            let is_container = matches!(
                current,
                StructuredValue::Array(_) | StructuredValue::Object(_)
            );
            if !is_container || max_depth.is_some_and(|max| depth >= max) {
                continue;
            }
            out.push(path.clone());
            match current {
                StructuredValue::Array(items) => {
                    for (i, item) in items.iter().enumerate().rev() {
                        stack.push((item, format!("{path}[{i}]"), depth + 1));
                    }
                }
                StructuredValue::Object(entries) => {
                    for (k, item) in entries.iter().rev() {
                        stack.push((item, format!("{path}.{k}"), depth + 1));
                    }
                }
                _ => {}
            }
        }
        out
    };
    let initial_expanded = collect_containers(Some(default_expanded_depth));
    let initial_path = selected_path.clone().unwrap_or_else(|| root_label.clone());
    let mut expanded_paths = use_signal(move || initial_expanded);
    let mut active_path = use_signal(move || initial_path);
    let all_paths = collect_containers(None);
    let expanded = expanded_paths.read();
    let mut rows = Vec::new();
    let mut walk: Vec<(&StructuredValue, String, String, Vec<String>, usize)> = vec![(
        &value,
        root_label.clone(),
        root_label.clone(),
        vec![root_label.clone()],
        0,
    )];
    while let Some((current, key, path, segments, depth)) = walk.pop() {
        let expandable = matches!(
            current,
            StructuredValue::Array(_) | StructuredValue::Object(_)
        );
        let is_expanded = expandable && expanded.iter().any(|item| item == &path);
        let (value_type, badge_class, preview) = match current {
            StructuredValue::Null => ("null", "bg-muted text-muted-foreground", "null".to_string()),
            StructuredValue::Bool(flag) => {
                ("bool", "bg-warning-subtle text-warning", flag.to_string())
            }
            StructuredValue::Number(num) => ("number", "bg-info-subtle text-info", num.clone()),
            StructuredValue::String(text) => (
                "string",
                "bg-success-subtle text-success",
                format!("\"{text}\""),
            ),
            StructuredValue::Array(items) => (
                "array",
                "bg-primary-subtle text-primary",
                format!("[{}]", items.len()),
            ),
            StructuredValue::Object(entries) => (
                "object",
                "bg-surface-hover text-foreground-secondary",
                format!("{{{}}}", entries.len()),
            ),
        };
        rows.push(StructuredTreeRow {
            path: path.clone(),
            segments: segments.clone(),
            key,
            depth,
            value_type,
            badge_class,
            preview,
            copy_value: current.to_string(),
            expandable,
            expanded: is_expanded,
        });
        if !is_expanded {
            continue;
        }
        match current {
            StructuredValue::Array(items) => {
                for (i, item) in items.iter().enumerate().rev() {
                    let child_key = format!("[{i}]");
                    let mut child_segments = segments.clone();
                    child_segments.push(child_key.clone());
                    walk.push((
                        item,
                        child_key.clone(),
                        format!("{path}{child_key}"),
                        child_segments,
                        depth + 1,
                    ));
                }
            }
            StructuredValue::Object(entries) => {
                for (k, item) in entries.iter().rev() {
                    let mut child_segments = segments.clone();
                    child_segments.push(k.clone());
                    walk.push((
                        item,
                        k.clone(),
                        format!("{path}.{k}"),
                        child_segments,
                        depth + 1,
                    ));
                }
            }
            _ => {}
        }
    }
    drop(expanded);
    let current_path = match selected_path {
        Some(path) => path,
        None => active_path(),
    };
    let breadcrumb_segments = rows
        .iter()
        .find(|row| row.path == current_path)
        .map(|row| row.segments.clone())
        .unwrap_or_else(|| vec![root_label.clone()]);
    let resolved_expand_all = if expand_all_label.is_empty() {
        translate("common-expand")
    } else {
        expand_all_label
    };
    let resolved_collapse_all = if collapse_all_label.is_empty() {
        translate("common-collapse-all")
    } else {
        collapse_all_label
    };
    let resolved_copy_path = if copy_path_label.is_empty() {
        translate("common-copy")
    } else {
        copy_path_label
    };
    let resolved_copy_value = if copy_value_label.is_empty() {
        translate("common-copy")
    } else {
        copy_value_label
    };

    rsx! {
        div {
            "data-vmux-structured-data": "",
            class: cn([
                "flex flex-col overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle",
                class.as_str(),
            ]),
            div { class: "flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle bg-card/90 px-3 py-1.5 text-ui-xs",
                nav {
                    aria_label: translate("editor-breadcrumb"),
                    "data-vmux-structured-breadcrumb": "",
                    class: "flex min-w-0 flex-1 items-center gap-1 overflow-x-auto text-muted-foreground",
                    for (idx, segment) in breadcrumb_segments.into_iter().enumerate() {
                        if idx > 0 {
                            span { class: "text-muted-foreground/45", "/" }
                        }
                        span { class: "truncate text-foreground-secondary", "{segment}" }
                    }
                }
                div { class: "flex shrink-0 items-center gap-1.5",
                    button {
                        r#type: "button",
                        "data-vmux-structured-expand-all": "",
                        class: "cursor-pointer rounded-md bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                        onclick: move |_| expanded_paths.set(all_paths.clone()),
                        "{resolved_expand_all}"
                    }
                    button {
                        r#type: "button",
                        "data-vmux-structured-collapse-all": "",
                        class: "cursor-pointer rounded-md bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                        onclick: move |_| expanded_paths.set(Vec::new()),
                        "{resolved_collapse_all}"
                    }
                }
            }
            div {
                role: "tree",
                "data-vmux-structured-tree": "",
                class: "divide-y divide-border-subtle/50 overflow-y-auto py-1",
                for row in rows {
                    {
                        let is_selected = row.path == current_path;
                        let indent_px = 10 + row.depth * 16;
                        let toggle_path = row.path.clone();
                        let select_path = row.path.clone();
                        let copy_path_val = row.path.clone();
                        let copy_val_text = row.copy_value.clone();
                        let row_class = if is_selected {
                            "group flex items-center gap-2 bg-surface-selected/60 pr-2 py-1 text-ui-xs"
                        } else {
                            "group flex items-center gap-2 pr-2 py-1 text-ui-xs hover:bg-surface-subtle"
                        };
                        rsx! {
                            div {
                                key: "{row.path}",
                                role: "treeitem",
                                aria_level: "{row.depth + 1}",
                                aria_expanded: row.expandable.then_some(row.expanded),
                                aria_selected: is_selected,
                                "data-path": "{row.path}",
                                "data-type": "{row.value_type}",
                                style: "padding-left: {indent_px}px;",
                                class: row_class,
                                onclick: move |_| {
                                    active_path.set(select_path.clone());
                                    if let Some(handler) = on_select_path {
                                        handler.call(select_path.clone());
                                    }
                                },
                                if row.expandable {
                                    button {
                                        r#type: "button",
                                        aria_label: if row.expanded { translate("common-collapse") } else { translate("common-expand") },
                                        class: "flex size-4 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-surface-hover hover:text-foreground",
                                        onclick: move |event: MouseEvent| {
                                            event.stop_propagation();
                                            let mut paths = expanded_paths.write();
                                            if let Some(pos) = paths.iter().position(|item| item == &toggle_path) {
                                                paths.remove(pos);
                                            } else {
                                                paths.push(toggle_path.clone());
                                            }
                                        },
                                        LineIconView {
                                            icon: if row.expanded { LineIcon::ChevronDown } else { LineIcon::ChevronRight },
                                            class: "size-3".to_string(),
                                        }
                                    }
                                } else {
                                    span { class: "inline-block size-4 shrink-0" }
                                }
                                span { class: "shrink-0 font-medium text-foreground", "{row.key}" }
                                span {
                                    class: cn(["shrink-0 rounded px-1.5 py-0.5 text-[10px] font-semibold", row.badge_class]),
                                    "{row.value_type}"
                                }
                                span { class: "min-w-0 flex-1 truncate text-muted-foreground", "{row.preview}" }
                                div { class: "flex shrink-0 items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100",
                                    button {
                                        r#type: "button",
                                        aria_label: "{resolved_copy_path}",
                                        title: "{resolved_copy_path}",
                                        "data-vmux-copy-path": "{row.path}",
                                        class: "cursor-pointer rounded px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-surface-hover hover:text-foreground",
                                        onclick: move |event: MouseEvent| {
                                            event.stop_propagation();
                                            let _ = bool::from(HostEffect::from(Clipboard(
                                                &copy_path_val,
                                            )));
                                            if let Some(handler) = on_copy_path {
                                                handler.call(copy_path_val.clone());
                                            }
                                        },
                                        "#"
                                    }
                                    button {
                                        r#type: "button",
                                        aria_label: "{resolved_copy_value}",
                                        title: "{resolved_copy_value}",
                                        "data-vmux-copy-value": "{row.path}",
                                        class: "flex size-5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-surface-hover hover:text-foreground",
                                        onclick: move |event: MouseEvent| {
                                            event.stop_propagation();
                                            let _ = bool::from(HostEffect::from(Clipboard(
                                                &copy_val_text,
                                            )));
                                            if let Some(handler) = on_copy_value {
                                                handler.call(copy_val_text.clone());
                                            }
                                        },
                                        LineIconView { icon: LineIcon::Copy, class: "size-3".to_string() }
                                    }
                                }
                            }
                        }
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

    #[component]
    fn FoldingViewerFixture(value: StructuredValue, default_expanded_depth: usize) -> Element {
        rsx! {
            StructuredDataViewer {
                value,
                default_expanded_depth,
            }
        }
    }

    #[test]
    fn structured_value_parses_json_and_flattens_with_folding() {
        let parsed = StructuredValue::try_from(
            r#"{"name":"vmux","ports":[8080,8443],"active":true,"note":null}"#,
        )
        .expect("valid json");

        let mut collapsed = VirtualDom::new_with_props(
            FoldingViewerFixture,
            FoldingViewerFixtureProps {
                value: parsed.clone(),
                default_expanded_depth: 0,
            },
        );
        collapsed.rebuild_in_place();
        let html = dioxus_ssr::render(&collapsed);
        assert_eq!(html.matches("role=\"treeitem\"").count(), 1, "{html}");
        assert!(html.contains("data-type=\"object\""), "{html}");

        let mut depth_one = VirtualDom::new_with_props(
            FoldingViewerFixture,
            FoldingViewerFixtureProps {
                value: parsed.clone(),
                default_expanded_depth: 1,
            },
        );
        depth_one.rebuild_in_place();
        let html = dioxus_ssr::render(&depth_one);
        assert_eq!(html.matches("role=\"treeitem\"").count(), 5, "{html}");
        assert!(html.contains("data-path=\"$.name\""), "{html}");
        assert!(html.contains("data-path=\"$.ports\""), "{html}");
        assert!(!html.contains("data-path=\"$.ports[0]\""), "{html}");

        let mut all = VirtualDom::new_with_props(
            FoldingViewerFixture,
            FoldingViewerFixtureProps {
                value: parsed,
                default_expanded_depth: 4,
            },
        );
        all.rebuild_in_place();
        let html = dioxus_ssr::render(&all);
        assert_eq!(html.matches("role=\"treeitem\"").count(), 7, "{html}");
        assert!(html.contains("data-path=\"$.ports[0]\""), "{html}");
        assert!(html.contains("data-path=\"$.active\""), "{html}");
        assert!(html.contains("data-path=\"$.note\""), "{html}");
    }

    #[component]
    fn StructuredViewerFixture() -> Element {
        let value = StructuredValue::Object(vec![
            ("service".into(), StructuredValue::String("relay".into())),
            ("retries".into(), StructuredValue::Number("3".into())),
            ("enabled".into(), StructuredValue::Bool(true)),
            ("extra".into(), StructuredValue::Null),
        ]);
        rsx! {
            StructuredDataViewer {
                value,
                default_expanded_depth: 2,
                selected_path: Some("$.service".to_string()),
            }
        }
    }

    #[test]
    fn structured_data_viewer_renders_tree_roles_badges_and_breadcrumb() {
        let mut dom = VirtualDom::new(StructuredViewerFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"tree\""), "{html}");
        assert!(html.contains("role=\"treeitem\""), "{html}");
        assert!(html.contains("data-type=\"string\""), "{html}");
        assert!(html.contains("data-type=\"number\""), "{html}");
        assert!(html.contains("data-type=\"bool\""), "{html}");
        assert!(html.contains("data-type=\"null\""), "{html}");
        assert!(html.contains("data-vmux-structured-breadcrumb"), "{html}");
        assert!(html.contains("data-vmux-copy-path=\"$.service\""), "{html}");
        assert!(
            html.contains("data-vmux-copy-value=\"$.service\""),
            "{html}"
        );
    }
}
