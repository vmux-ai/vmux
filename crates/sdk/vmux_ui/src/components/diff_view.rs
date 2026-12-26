use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

pub use crate::components::diff_viewer::{
    DiffLine, DiffLineKind, DiffSplitRow, DiffViewMode, DiffViewer,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

impl DiffHunk {
    pub fn flatten_lines(&self) -> Vec<DiffLine> {
        let mut out = Vec::with_capacity(self.lines.len() + usize::from(!self.header.is_empty()));
        if !self.header.is_empty() {
            out.push(DiffLine {
                kind: DiffLineKind::HunkHeader,
                old_line: None,
                new_line: None,
                content: self.header.clone(),
            });
        }
        out.extend(self.lines.iter().cloned());
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFileSection {
    pub path: String,
    pub old_path: Option<String>,
    pub status_label: Option<String>,
    pub collapsed: bool,
    pub hunks: Vec<DiffHunk>,
    pub lines: Vec<DiffLine>,
}

impl DiffFileSection {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            old_path: None,
            status_label: None,
            collapsed: false,
            hunks: Vec::new(),
            lines: Vec::new(),
        }
    }

    pub fn flattened_lines(&self) -> Vec<DiffLine> {
        if self.hunks.is_empty() {
            return self.lines.clone();
        }
        let mut out = Vec::new();
        for hunk in &self.hunks {
            out.extend(hunk.flatten_lines());
        }
        out
    }

    pub fn stats(&self) -> (usize, usize) {
        let lines = self.flattened_lines();
        let added = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Added)
            .count();
        let deleted = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Deleted)
            .count();
        (added, deleted)
    }
}

#[component]
pub fn DiffView(
    #[props(default)] files: Vec<DiffFileSection>,
    #[props(default)] lines: Vec<DiffLine>,
    #[props(default)] title: String,
    #[props(default)] mode: DiffViewMode,
    #[props(default)] on_mode_change: Option<EventHandler<DiffViewMode>>,
    #[props(default)] collapsed_paths: Vec<String>,
    #[props(default)] on_toggle_file: Option<EventHandler<String>>,
    #[props(default = 24.0)] row_height: f64,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 6)] overscan: usize,
    #[props(default)] empty_label: String,
    #[props(default)] class: String,
) -> Element {
    if files.is_empty() {
        return rsx! {
            DiffViewer {
                lines,
                mode,
                on_mode_change,
                title,
                row_height,
                viewport_height,
                overscan,
                class,
            }
        };
    }

    let (total_added, total_deleted) = files.iter().fold((0usize, 0usize), |(a, d), file| {
        let (fa, fd) = file.stats();
        (a + fa, d + fd)
    });
    let file_count = files.len();
    let mode_attr = if mode == DiffViewMode::Split {
        "split"
    } else {
        "unified"
    };
    let resolved_empty = if empty_label.is_empty() {
        translate("diff-viewer-empty")
    } else {
        empty_label
    };

    rsx! {
        div {
            "data-vmux-diff-view": "",
            "data-vmux-diff-mode": mode_attr,
            "data-vmux-diff-files": "{file_count}",
            class: cn(["space-y-3", class.as_str()]),
            div {
                "data-vmux-diff-toolbar": "",
                class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border-subtle bg-card px-3 py-1.5 text-ui-xs",
                div { class: "flex min-w-0 items-center gap-2 font-mono",
                    if !title.is_empty() {
                        span { class: "truncate font-medium text-foreground", "{title}" }
                    }
                    span { class: "text-success", "+{total_added}" }
                    span { class: "text-destructive", "-{total_deleted}" }
                }
                if let Some(handler) = on_mode_change {
                    div { class: "inline-flex items-center gap-1 rounded-md bg-surface-subtle p-0.5",
                        button {
                            r#type: "button",
                            aria_pressed: mode == DiffViewMode::Unified,
                            "data-vmux-diff-mode-unified": "",
                            class: if mode == DiffViewMode::Unified {
                                "cursor-pointer rounded bg-card px-2 py-0.5 text-[11px] font-medium text-foreground"
                            } else {
                                "cursor-pointer rounded px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                            },
                            onclick: move |_| handler.call(DiffViewMode::Unified),
                            {translate("diff-viewer-unified")}
                        }
                        button {
                            r#type: "button",
                            aria_pressed: mode == DiffViewMode::Split,
                            "data-vmux-diff-mode-split": "",
                            class: if mode == DiffViewMode::Split {
                                "cursor-pointer rounded bg-card px-2 py-0.5 text-[11px] font-medium text-foreground"
                            } else {
                                "cursor-pointer rounded px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                            },
                            onclick: move |_| handler.call(DiffViewMode::Split),
                            {translate("diff-viewer-split")}
                        }
                    }
                }
            }
            for file in files {
                {
                    let is_collapsed =
                        file.collapsed || collapsed_paths.iter().any(|path| path == &file.path);
                    rsx! {
                        DiffFileCard {
                            key: "diff-file-{file.path}",
                            file,
                            mode,
                            collapsed: is_collapsed,
                            on_toggle_file,
                            row_height,
                            viewport_height,
                            overscan,
                            empty_label: resolved_empty.clone(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DiffFileCard(
    file: DiffFileSection,
    mode: DiffViewMode,
    collapsed: bool,
    on_toggle_file: Option<EventHandler<String>>,
    row_height: f64,
    viewport_height: f64,
    overscan: usize,
    empty_label: String,
) -> Element {
    let (added, deleted) = file.stats();
    let flattened = file.flattened_lines();
    let toggle_path = file.path.clone();
    let display_path = match &file.old_path {
        Some(old) if old != &file.path => format!("{old} → {}", file.path),
        _ => file.path.clone(),
    };
    let toggle_label = if collapsed {
        translate("common-expand")
    } else {
        translate("common-collapse")
    };

    rsx! {
        section {
            "data-vmux-diff-file": "{file.path}",
            "data-collapsed": if collapsed { "true" } else { "false" },
            class: "overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle",
            div { class: "flex items-center justify-between gap-2 border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs",
                div { class: "flex min-w-0 items-center gap-2",
                    if let Some(handler) = on_toggle_file {
                        button {
                            r#type: "button",
                            aria_expanded: if collapsed { "false" } else { "true" },
                            aria_label: "{toggle_label}",
                            "data-vmux-diff-file-toggle": "{file.path}",
                            class: "flex size-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                            onclick: move |_| handler.call(toggle_path.clone()),
                            LineIconView {
                                icon: if collapsed { LineIcon::ChevronRight } else { LineIcon::ChevronDown },
                                class: "size-3.5".to_string(),
                            }
                        }
                    }
                    if let Some(status) = &file.status_label {
                        span { class: "shrink-0 rounded bg-surface-subtle px-1.5 py-0.5 text-[10px] font-semibold text-muted-foreground",
                            "{status}"
                        }
                    }
                    span { class: "truncate font-medium text-foreground", "{display_path}" }
                }
                div { class: "flex shrink-0 items-center gap-2",
                    span { class: "text-success", "+{added}" }
                    span { class: "text-destructive", "-{deleted}" }
                }
            }
            if !collapsed {
                if flattened.is_empty() {
                    div { class: "flex items-center justify-center px-4 py-6 font-sans text-ui-xs text-muted-foreground",
                        "{empty_label}"
                    }
                } else {
                    DiffViewer {
                        lines: flattened,
                        mode,
                        hide_header: true,
                        row_height,
                        viewport_height,
                        overscan,
                        class: "rounded-none ring-0".to_string(),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    fn sample_files() -> Vec<DiffFileSection> {
        vec![
            DiffFileSection {
                path: "crates/sdk/vmux_ui/src/lib.rs".into(),
                old_path: None,
                status_label: Some("M".into()),
                collapsed: false,
                hunks: vec![DiffHunk {
                    header: "@@ -1,3 +1,4 @@".into(),
                    lines: vec![
                        DiffLine {
                            kind: DiffLineKind::Context,
                            old_line: Some(1),
                            new_line: Some(1),
                            content: "pub mod components;".into(),
                        },
                        DiffLine {
                            kind: DiffLineKind::Deleted,
                            old_line: Some(2),
                            new_line: None,
                            content: "pub use old::Widget;".into(),
                        },
                        DiffLine {
                            kind: DiffLineKind::Added,
                            old_line: None,
                            new_line: Some(2),
                            content: "pub use components::toast_host::ToastHost;".into(),
                        },
                    ],
                }],
                lines: Vec::new(),
            },
            DiffFileSection {
                path: "crates/sdk/vmux_ui/src/components/code_view.rs".into(),
                old_path: Some("crates/sdk/vmux_ui/src/components/old_code.rs".into()),
                status_label: Some("R".into()),
                collapsed: false,
                hunks: Vec::new(),
                lines: vec![DiffLine {
                    kind: DiffLineKind::Added,
                    old_line: None,
                    new_line: Some(1),
                    content: "pub struct CodeView;".into(),
                }],
            },
        ]
    }

    #[component]
    fn MultiFileDiffFixture(mode: DiffViewMode, collapsed_paths: Vec<String>) -> Element {
        let mut last_mode = use_signal(String::new);
        let mut last_toggle = use_signal(String::new);
        rsx! {
            DiffView {
                title: "Phase 1C Diff".to_string(),
                files: sample_files(),
                mode,
                collapsed_paths,
                on_mode_change: move |next| {
                    last_mode.set(match next {
                        DiffViewMode::Unified => "unified".into(),
                        DiffViewMode::Split => "split".into(),
                    });
                },
                on_toggle_file: move |path| last_toggle.set(path),
            }
            div { "mode={last_mode} toggle={last_toggle}" }
        }
    }

    #[test]
    fn diff_view_renders_unified_and_split_layouts_with_collapsible_headers() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut unified_dom = VirtualDom::new_with_props(
            MultiFileDiffFixture,
            MultiFileDiffFixtureProps {
                mode: DiffViewMode::Unified,
                collapsed_paths: vec!["crates/sdk/vmux_ui/src/components/code_view.rs".into()],
            },
        );
        let rendered = unified_dom.rebuild_to_vec();
        let unified_html = dioxus_ssr::render(&unified_dom);
        assert!(
            unified_html.contains("data-vmux-diff-view"),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("data-vmux-diff-mode=\"unified\""),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("data-vmux-diff-files=\"2\""),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("data-vmux-diff-line-kind=\"hunk\""),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("data-vmux-diff-line-kind=\"added\""),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("data-vmux-diff-line-kind=\"deleted\""),
            "{unified_html}"
        );
        assert!(
            unified_html.contains("aria-expanded=\"false\""),
            "{unified_html}"
        );
        assert!(
            !unified_html.contains("pub struct CodeView;"),
            "{unified_html}"
        );

        let split_btn = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-pressed",
                    value: AttributeValue::Bool(false),
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .expect("split mode button");
        let file_toggle = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "data-vmux-diff-file-toggle",
                    value: AttributeValue::Text(text),
                    id,
                    ..
                } if text == "crates/sdk/vmux_ui/src/lib.rs" => Some(*id),
                _ => None,
            })
            .expect("file toggle button");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        unified_dom
            .runtime()
            .handle_event("click", click(), split_btn);
        unified_dom
            .runtime()
            .handle_event("click", click(), file_toggle);
        unified_dom.render_immediate_to_vec();
        let updated = dioxus_ssr::render(&unified_dom);
        assert!(
            updated.contains("mode=split toggle=crates/sdk/vmux_ui/src/lib.rs"),
            "{updated}"
        );

        let mut split_dom = VirtualDom::new_with_props(
            MultiFileDiffFixture,
            MultiFileDiffFixtureProps {
                mode: DiffViewMode::Split,
                collapsed_paths: Vec::new(),
            },
        );
        split_dom.rebuild_in_place();
        let split_html = dioxus_ssr::render(&split_dom);
        assert!(
            split_html.contains("data-vmux-diff-mode=\"split\""),
            "{split_html}"
        );
        assert!(
            split_html.contains("data-vmux-diff-split-row"),
            "{split_html}"
        );
        assert!(split_html.contains("pub struct CodeView;"), "{split_html}");
        assert!(
            split_html.contains("old_code.rs → crates/sdk/vmux_ui/src/components/code_view.rs"),
            "{split_html}"
        );
    }
}
