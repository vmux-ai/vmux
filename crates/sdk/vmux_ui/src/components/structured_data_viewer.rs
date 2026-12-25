use crate::clipboard::Clipboard;
use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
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

impl StructuredValue {
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "bool",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    pub const fn type_badge_class(&self) -> &'static str {
        match self {
            Self::String(_) => "bg-success-subtle text-success",
            Self::Number(_) => "bg-info-subtle text-info",
            Self::Bool(_) => "bg-warning-subtle text-warning",
            Self::Null => "bg-muted text-muted-foreground",
            Self::Array(_) => "bg-primary-subtle text-primary",
            Self::Object(_) => "bg-surface-hover text-foreground-secondary",
        }
    }

    pub fn is_container(&self) -> bool {
        matches!(self, Self::Array(_) | Self::Object(_))
    }

    pub fn inline_preview(&self) -> String {
        match self {
            Self::Null => "null".to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Number(value) => value.clone(),
            Self::String(value) => format!("\"{value}\""),
            Self::Array(items) => format!("[{}]", items.len()),
            Self::Object(entries) => format!("{{{}}}", entries.len()),
        }
    }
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

struct TreeWalkNode {
    key: String,
    path: String,
    segments: Vec<String>,
    depth: usize,
}

impl TreeWalkNode {
    fn child(&self, key: String, path: String) -> Self {
        let mut segments = self.segments.clone();
        segments.push(key.clone());
        Self {
            key,
            path,
            segments,
            depth: self.depth + 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuredTree {
    pub root_label: String,
    pub value: StructuredValue,
}

impl StructuredTree {
    pub fn expanded_to_depth(&self, max_depth: usize) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_containers(&self.value, &self.root_label, 0, Some(max_depth), &mut out);
        out
    }

    pub fn all_container_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_containers(&self.value, &self.root_label, 0, None, &mut out);
        out
    }

    pub fn visible_rows(&self, expanded: &[String]) -> Vec<StructuredTreeRow> {
        let mut rows = Vec::new();
        let root = TreeWalkNode {
            key: self.root_label.clone(),
            path: self.root_label.clone(),
            segments: vec![self.root_label.clone()],
            depth: 0,
        };
        self.push_rows(&self.value, root, expanded, &mut rows);
        rows
    }

    fn collect_containers(
        &self,
        value: &StructuredValue,
        path: &str,
        depth: usize,
        limit: Option<usize>,
        out: &mut Vec<String>,
    ) {
        if !value.is_container() || limit.is_some_and(|max| depth >= max) {
            return;
        }
        out.push(path.to_string());
        match value {
            StructuredValue::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.collect_containers(item, &format!("{path}[{i}]"), depth + 1, limit, out);
                }
            }
            StructuredValue::Object(entries) => {
                for (k, item) in entries {
                    self.collect_containers(item, &format!("{path}.{k}"), depth + 1, limit, out);
                }
            }
            _ => {}
        }
    }

    fn push_rows(
        &self,
        value: &StructuredValue,
        node: TreeWalkNode,
        expanded: &[String],
        rows: &mut Vec<StructuredTreeRow>,
    ) {
        let expandable = value.is_container();
        let is_expanded = expandable && expanded.iter().any(|item| item == &node.path);
        rows.push(StructuredTreeRow {
            path: node.path.clone(),
            segments: node.segments.clone(),
            key: node.key.clone(),
            depth: node.depth,
            value_type: value.type_name(),
            badge_class: value.type_badge_class(),
            preview: value.inline_preview(),
            copy_value: value.to_string(),
            expandable,
            expanded: is_expanded,
        });
        if !is_expanded {
            return;
        }
        match value {
            StructuredValue::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    let key = format!("[{i}]");
                    let child = node.child(key.clone(), format!("{}{key}", node.path));
                    self.push_rows(item, child, expanded, rows);
                }
            }
            StructuredValue::Object(entries) => {
                for (k, item) in entries {
                    let child = node.child(k.clone(), format!("{}.{k}", node.path));
                    self.push_rows(item, child, expanded, rows);
                }
            }
            _ => {}
        }
    }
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
    let tree = StructuredTree {
        root_label: root_label.clone(),
        value,
    };
    let initial_expanded = tree.expanded_to_depth(default_expanded_depth);
    let initial_path = selected_path.clone().unwrap_or(root_label);
    let mut expanded_paths = use_signal(move || initial_expanded);
    let mut active_path = use_signal(move || initial_path);
    let all_paths = tree.all_container_paths();
    let rows = tree.visible_rows(&expanded_paths.read());
    let current_path = match selected_path {
        Some(path) => path,
        None => active_path(),
    };
    let breadcrumb_segments = rows
        .iter()
        .find(|row| row.path == current_path)
        .map(|row| row.segments.clone())
        .unwrap_or_else(|| vec![tree.root_label.clone()]);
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
                                            Clipboard::write(&copy_path_val);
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
                                            Clipboard::write(&copy_val_text);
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

    #[test]
    fn structured_value_parses_json_and_flattens_with_folding() {
        let parsed = StructuredValue::try_from(
            r#"{"name":"vmux","ports":[8080,8443],"active":true,"note":null}"#,
        )
        .expect("valid json");
        let tree = StructuredTree {
            root_label: "$".into(),
            value: parsed,
        };
        let collapsed = tree.visible_rows(&[]);
        assert_eq!(collapsed.len(), 1);
        assert_eq!(collapsed[0].value_type, "object");
        assert!(!collapsed[0].expanded);

        let depth_one = tree.visible_rows(&tree.expanded_to_depth(1));
        assert_eq!(depth_one.len(), 5);
        assert!(
            depth_one
                .iter()
                .any(|row| row.path == "$.name" && row.value_type == "string")
        );
        assert!(
            depth_one
                .iter()
                .any(|row| row.path == "$.ports" && row.value_type == "array" && !row.expanded)
        );

        let all = tree.visible_rows(&tree.all_container_paths());
        assert_eq!(all.len(), 7);
        assert!(
            all.iter()
                .any(|row| row.path == "$.ports[0]" && row.value_type == "number")
        );
        assert!(
            all.iter()
                .any(|row| row.path == "$.active" && row.value_type == "bool")
        );
        assert!(
            all.iter()
                .any(|row| row.path == "$.note" && row.value_type == "null")
        );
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
