use crate::cn::cn;
use crate::components::copy::CopyButton;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodeTokenTone {
    #[default]
    Plain,
    Keyword,
    Type,
    Function,
    String,
    Number,
    Comment,
    Operator,
    Variable,
    Attribute,
    Punctuation,
}

impl CodeTokenTone {
    pub const fn class(self) -> &'static str {
        match self {
            Self::Plain => "text-foreground",
            Self::Keyword => "font-medium text-[var(--syntax-shell-keyword)]",
            Self::Type => "text-primary",
            Self::Function => "font-medium text-[var(--syntax-shell-command)]",
            Self::String => "text-[var(--syntax-shell-string)]",
            Self::Number => "text-[var(--syntax-shell-number)]",
            Self::Comment => "italic text-[var(--syntax-shell-comment)]",
            Self::Operator => "text-[var(--syntax-shell-operator)]",
            Self::Variable => "text-[var(--syntax-shell-variable)]",
            Self::Attribute => "text-[var(--syntax-shell-option)]",
            Self::Punctuation => "text-muted-foreground",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    pub text: String,
    pub tone: CodeTokenTone,
    pub color_rgb: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
}

impl CodeSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: CodeTokenTone::Plain,
            color_rgb: None,
            bold: false,
            italic: false,
        }
    }

    pub fn toned(text: impl Into<String>, tone: CodeTokenTone) -> Self {
        Self {
            text: text.into(),
            tone,
            color_rgb: None,
            bold: false,
            italic: false,
        }
    }

    pub fn rgb(text: impl Into<String>, fg: [u8; 3], bold: bool, italic: bool) -> Self {
        Self {
            text: text.into(),
            tone: CodeTokenTone::Plain,
            color_rgb: Some(fg),
            bold,
            italic,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    pub line_number: usize,
    pub spans: Vec<CodeSpan>,
    pub highlighted: bool,
}

impl CodeLine {
    pub fn plain(line_number: usize, text: impl Into<String>) -> Self {
        Self {
            line_number,
            spans: vec![CodeSpan::plain(text)],
            highlighted: false,
        }
    }

    pub fn from_spans(line_number: usize, spans: Vec<CodeSpan>) -> Self {
        Self {
            line_number,
            spans,
            highlighted: false,
        }
    }

    pub fn from_source(source: &str) -> Vec<Self> {
        if source.is_empty() {
            return Vec::new();
        }
        source
            .lines()
            .enumerate()
            .map(|(index, line)| Self::plain(index + 1, line))
            .collect()
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }
}

#[component]
pub fn CodeView(
    #[props(default)] lines: Vec<CodeLine>,
    #[props(default)] source: String,
    #[props(default)] highlighted_lines: Vec<usize>,
    #[props(default)] title: String,
    #[props(default)] language: String,
    #[props(default = true)] show_line_numbers: bool,
    #[props(default = true)] show_copy: bool,
    #[props(default = true)] virtualized: bool,
    #[props(default = 22.0)] row_height: f64,
    #[props(default = 360.0)] viewport_height: f64,
    #[props(default = 6)] overscan: usize,
    #[props(default)] on_line_click: Option<EventHandler<usize>>,
    #[props(default)] class: String,
) -> Element {
    let resolved_lines = if lines.is_empty() && !source.is_empty() {
        CodeLine::from_source(&source)
    } else {
        lines
    };
    let line_count = resolved_lines.len();
    let copy_text = if !source.is_empty() {
        source
    } else {
        resolved_lines
            .iter()
            .map(CodeLine::plain_text)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let show_header = !title.is_empty() || !language.is_empty() || show_copy;
    let header = show_header.then(|| {
        rsx! {
            div {
                "data-vmux-code-header": "",
                class: "flex items-center justify-between gap-2 border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs backdrop-blur-xs",
                div { class: "flex min-w-0 items-center gap-2",
                    if !title.is_empty() {
                        span { class: "truncate font-mono font-medium text-foreground", "{title}" }
                    }
                    if !language.is_empty() {
                        span {
                            "data-vmux-code-language": "{language}",
                            class: "shrink-0 rounded bg-surface-subtle px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                            "{language}"
                        }
                    }
                }
                if show_copy {
                    CopyButton { text: copy_text }
                }
            }
        }
    });

    if !virtualized {
        let scroll_style = format!("max-height: {viewport_height}px;");
        return rsx! {
            div {
                "data-vmux-code-view": "",
                "data-vmux-code-lines": "{line_count}",
                "data-vmux-code-virtualized": "false",
                class: cn([
                    "overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle",
                    class.as_str(),
                ]),
                if let Some(header_el) = header {
                    {header_el}
                }
                div {
                    class: "overflow-auto",
                    style: "{scroll_style}",
                    for line in resolved_lines {
                        {
                            let is_highlighted = line.highlighted
                                || highlighted_lines.contains(&line.line_number);
                            rsx! {
                                CodeLineRow {
                                    key: "code-line-{line.line_number}",
                                    line,
                                    highlighted: is_highlighted,
                                    show_line_numbers,
                                    height: row_height,
                                    on_line_click,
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
            "data-vmux-code-view": "",
            "data-vmux-code-lines": "{line_count}",
            "data-vmux-code-virtualized": "true",
            class: cn([
                "overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle",
                class.as_str(),
            ]),
            VirtualList {
                item_count: line_count,
                item_height: row_height,
                viewport_height,
                overscan,
                header,
                render_row: move |vrow: VirtualListRow| {
                    let Some(line) = resolved_lines.get(vrow.index) else {
                        return rsx! {};
                    };
                    let is_highlighted = line.highlighted
                        || highlighted_lines.contains(&line.line_number);
                    rsx! {
                        CodeLineRow {
                            line: line.clone(),
                            highlighted: is_highlighted,
                            show_line_numbers,
                            height: vrow.height,
                            on_line_click,
                        }
                    }
                },
            }
        }
    }
}

#[component]
pub fn CodeBlock(
    #[props(default)] lines: Vec<CodeLine>,
    #[props(default)] source: String,
    #[props(default)] highlighted_lines: Vec<usize>,
    #[props(default)] title: String,
    #[props(default)] language: String,
    #[props(default = true)] show_line_numbers: bool,
    #[props(default = true)] show_copy: bool,
    #[props(default = 320.0)] max_height: f64,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        CodeView {
            lines,
            source,
            highlighted_lines,
            title,
            language,
            show_line_numbers,
            show_copy,
            virtualized: false,
            viewport_height: max_height,
            class,
        }
    }
}

#[component]
fn CodeLineRow(
    line: CodeLine,
    highlighted: bool,
    show_line_numbers: bool,
    height: f64,
    on_line_click: Option<EventHandler<usize>>,
) -> Element {
    let line_number = line.line_number;
    let row_class = if highlighted {
        "flex items-center gap-3 border-l-2 border-primary bg-primary-subtle px-3 text-[11px] leading-none"
    } else {
        "flex items-center gap-3 border-l-2 border-transparent px-3 text-[11px] leading-none hover:bg-surface-subtle"
    };
    let clickable_class = if on_line_click.is_some() {
        "cursor-pointer"
    } else {
        ""
    };

    rsx! {
        div {
            "data-vmux-code-line": "{line_number}",
            "data-highlighted": highlighted.then_some("true"),
            style: "height: {height}px;",
            class: cn([row_class, clickable_class]),
            onclick: move |_| {
                if let Some(handler) = on_line_click {
                    handler.call(line_number);
                }
            },
            if show_line_numbers {
                span {
                    "data-vmux-code-gutter": "{line_number}",
                    class: "w-10 shrink-0 text-right tabular-nums text-muted-foreground/55 select-none",
                    "{line_number}"
                }
            }
            code { class: "min-w-0 flex-1 truncate whitespace-pre",
                for (index, span) in line.spans.into_iter().enumerate() {
                    {
                        let span_style = span
                            .color_rgb
                            .map(|[r, g, b]| format!("color: rgb({r}, {g}, {b});"));
                        let span_class = cn([
                            if span.color_rgb.is_some() { "" } else { span.tone.class() },
                            if span.bold { "font-semibold" } else { "" },
                            if span.italic { "italic" } else { "" },
                        ]);
                        rsx! {
                            span {
                                key: "span-{line_number}-{index}",
                                class: span_class,
                                style: span_style,
                                "{span.text}"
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
    fn TokenizedCodeFixture() -> Element {
        let lines = vec![
            CodeLine::from_spans(
                1,
                vec![
                    CodeSpan::toned("pub fn ", CodeTokenTone::Keyword),
                    CodeSpan::toned("greet", CodeTokenTone::Function),
                    CodeSpan::plain("() {"),
                ],
            ),
            CodeLine::from_spans(
                2,
                vec![CodeSpan::rgb(
                    "    println!(\"hi\");",
                    [120, 200, 140],
                    true,
                    false,
                )],
            ),
            CodeLine::plain(3, "}"),
        ];
        rsx! {
            CodeView {
                title: "src/main.rs".to_string(),
                language: "rust".to_string(),
                lines,
                highlighted_lines: vec![2],
                virtualized: false,
            }
        }
    }

    #[test]
    fn code_view_renders_gutter_highlighted_lines_and_pre_tokenized_spans() {
        let mut dom = VirtualDom::new(TokenizedCodeFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-code-view"), "{html}");
        assert!(html.contains("src/main.rs"), "{html}");
        assert!(html.contains("data-vmux-code-language=\"rust\""), "{html}");
        assert!(html.contains("data-vmux-code-gutter=\"1\""), "{html}");
        assert!(html.contains("data-vmux-code-gutter=\"2\""), "{html}");
        assert!(html.contains("data-highlighted=\"true\""), "{html}");
        assert!(html.contains("color: rgb(120, 200, 140);"), "{html}");
        assert!(html.contains("font-semibold"), "{html}");
    }

    #[component]
    fn LargeVirtualizedCodeFixture() -> Element {
        let lines: Vec<CodeLine> = (1..=5_000)
            .map(|num| CodeLine::plain(num, format!("let line_{num} = {num};")))
            .collect();
        rsx! {
            CodeView {
                lines,
                row_height: 22.0,
                viewport_height: 220.0,
                overscan: 2,
                virtualized: true,
            }
        }
    }

    #[test]
    fn code_view_virtualizes_large_files_to_bounded_dom() {
        let mut dom = VirtualDom::new(LargeVirtualizedCodeFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-code-lines=\"5000\""), "{html}");
        let rendered = html.matches("data-vmux-code-line=\"").count();
        assert!(
            rendered > 0 && rendered < 30,
            "expected bounded virtualized lines, got {rendered}"
        );
    }
}
