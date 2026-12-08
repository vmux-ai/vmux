use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::MarkdownParser;

mod offset;
mod syntax;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineSpanKind {
    BlockMarker,
    Code,
    Strong,
    Emph,
    Strike,
    Link,
    WikiLink,
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpanNode {
    Text {
        start: u32,
        end: u32,
    },
    Syntax {
        kind: InlineSpanKind,
        start: u32,
        prefix_end: u32,
        suffix_start: u32,
        end: u32,
        children: Vec<InlineSpanNode>,
    },
}

impl InlineSpanNode {
    pub fn start(&self) -> u32 {
        match self {
            Self::Text { start, .. } | Self::Syntax { start, .. } => *start,
        }
    }

    pub fn end(&self) -> u32 {
        match self {
            Self::Text { end, .. } | Self::Syntax { end, .. } => *end,
        }
    }
}

struct OpenSyntax {
    kind: InlineSpanKind,
    start: usize,
    end: usize,
    prefix_end: Option<usize>,
    suffix_start: Option<usize>,
    children: Vec<InlineSpanNode>,
}

#[derive(Clone, Copy)]
pub struct InlineSource<'a> {
    source: &'a str,
}

impl<'a> InlineSource<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source }
    }

    pub fn parse_nodes(self, heading_level: Option<u8>) -> Vec<InlineSpanNode> {
        let char_offsets = Self::byte_to_char_offsets(self.source);
        let total_chars = char_offsets[self.source.len()];
        let heading_prefix = Self::heading_prefix_bytes(self.source, heading_level);
        let mut stack: Vec<OpenSyntax> = Vec::new();
        let mut opened: Vec<bool> = Vec::new();
        let mut plain_images: Vec<bool> = Vec::new();
        let mut roots: Vec<InlineSpanNode> = Vec::new();
        let mut image_depth = 0usize;

        for (event, range) in
            Parser::new_ext(self.source, MarkdownParser::document_options()).into_offset_iter()
        {
            match event {
                Event::Start(tag) => {
                    if let Tag::Image { link_type, .. } = &tag {
                        let is_plain = matches!(
                            link_type,
                            LinkType::Inline
                                | LinkType::Reference
                                | LinkType::Collapsed
                                | LinkType::Shortcut
                        );
                        plain_images.push(is_plain);
                        if is_plain {
                            image_depth += 1;
                        }
                    }
                    if let Some(open) = self.open_syntax(&tag, range.start, range.end) {
                        stack.push(open);
                        opened.push(true);
                    } else {
                        opened.push(false);
                    }
                }
                Event::End(tag) => {
                    if matches!(tag, TagEnd::Image) && plain_images.pop() == Some(true) {
                        image_depth = image_depth.saturating_sub(1);
                    }
                    if opened.pop() == Some(true)
                        && let Some(open) = stack.pop()
                    {
                        let open_start = open.start;
                        let open_end = open.end;
                        let node = self.close_syntax(open, &char_offsets);
                        if image_depth == 0 {
                            self.record_child_bounds(&mut stack, open_start, open_end);
                        }
                        Self::push_node(&mut stack, &mut roots, node);
                    }
                }
                Event::Code(_) if image_depth == 0 => {
                    self.record_child_bounds(&mut stack, range.start, range.end);
                    let node = self.code_span_node(range.start, range.end, &char_offsets);
                    Self::push_node(&mut stack, &mut roots, node);
                }
                Event::Text(text) if image_depth == 0 => {
                    self.record_child_bounds(&mut stack, range.start, range.end);
                    if let Some(escape) =
                        self.escape_node(&text, range.start, range.end, &char_offsets)
                    {
                        Self::push_node(&mut stack, &mut roots, escape);
                    }
                }
                Event::SoftBreak | Event::HardBreak | Event::InlineHtml(_) if image_depth == 0 => {
                    self.record_child_bounds(&mut stack, range.start, range.end);
                }
                _ => {}
            }
        }
        while let Some(open) = stack.pop() {
            let node = self.close_syntax(open, &char_offsets);
            Self::push_node(&mut stack, &mut roots, node);
        }
        if let Some(prefix_bytes) = heading_prefix {
            let prefix_chars = char_offsets[prefix_bytes];
            let children = Self::fill_gaps(roots, prefix_chars, total_chars);
            return vec![InlineSpanNode::Syntax {
                kind: InlineSpanKind::BlockMarker,
                start: 0,
                prefix_end: prefix_chars,
                suffix_start: total_chars,
                end: total_chars,
                children,
            }];
        }
        Self::fill_gaps(roots, 0, total_chars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live_preview(source: &str, heading_level: Option<u8>, caret: u32) -> String {
        let chars: Vec<char> = source.chars().collect();
        let nodes = InlineSource::new(source).parse_nodes(heading_level);
        let mut output = String::new();
        append_live(&chars, &nodes, caret, &mut output);
        output
    }

    fn append_live(source: &[char], nodes: &[InlineSpanNode], caret: u32, output: &mut String) {
        for node in nodes {
            match node {
                InlineSpanNode::Text { start, end } => {
                    for character in &source[*start as usize..*end as usize] {
                        output.push(if *character == '\n' { ' ' } else { *character });
                    }
                }
                InlineSpanNode::Syntax {
                    start,
                    prefix_end,
                    suffix_start,
                    end,
                    children,
                    ..
                } => {
                    let reveal = *start <= caret && caret <= *end;
                    if reveal {
                        output.extend(&source[*start as usize..*prefix_end as usize]);
                    }
                    append_live(source, children, caret, output);
                    if reveal {
                        output.extend(&source[*suffix_start as usize..*end as usize]);
                    }
                }
            }
        }
    }

    #[test]
    fn reveals_only_active_inline_syntax_and_unicode_positions() {
        let source = "日本 `code` and **bold** with [link](https://vmux.ai)";
        assert_eq!(
            live_preview(source, None, 1),
            "日本 code and bold with link"
        );
        assert_eq!(
            live_preview(source, None, 5),
            "日本 `code` and bold with link"
        );
        assert_eq!(
            live_preview(source, None, 17),
            "日本 code and **bold** with link"
        );
        assert_eq!(
            live_preview(source, None, 32),
            "日本 code and bold with [link](https://vmux.ai)"
        );
    }

    #[test]
    fn uses_wiki_link_label_and_ignores_wiki_links_inside_code() {
        let source = "See [[projects/vmux|vmux project]] and `[[literal]]` now";
        assert_eq!(
            live_preview(source, None, 1),
            "See vmux project and [[literal]] now"
        );
        assert_eq!(
            live_preview(source, None, 10),
            "See [[projects/vmux|vmux project]] and [[literal]] now"
        );
    }

    #[test]
    fn heading_marker_and_escapes_preserve_unicode_offsets() {
        let source = "## 日本語 **太字** \\*文字\\*";
        assert_eq!(live_preview(source, Some(2), 1), "## 日本語 太字 *文字*");
        assert_eq!(
            live_preview(source, Some(2), 9),
            "## 日本語 **太字** *文字*"
        );
        assert_eq!(live_preview(source, Some(2), 5), "## 日本語 太字 *文字*");
    }

    #[test]
    fn rendered_char_offset_stays_on_utf8_boundaries_for_multiline_code_spans_with_emoji() {
        let source = "`a\né 😀`";
        for target in 0..8 {
            let mapped = InlineSource::new(source).rendered_char_offset(target);
            assert!(mapped as usize <= source.chars().count());
        }
        assert_eq!(InlineSource::new(source).rendered_char_offset(2), 3);
        assert_eq!(InlineSource::new(source).rendered_char_offset(4), 5);
    }

    #[test]
    fn list_prefix_uses_markdown_parser() {
        assert_eq!(InlineSource::list_marker_prefix_len("- item"), Some((0, 2)));
        assert_eq!(
            InlineSource::list_marker_prefix_len("  12. item"),
            Some((2, 6))
        );
        assert_eq!(
            InlineSource::list_marker_prefix_len("- [ ] task"),
            Some((0, 6))
        );
        assert_eq!(
            InlineSource::list_marker_prefix_len("  * [x] done"),
            Some((2, 8))
        );
        assert_eq!(InlineSource::list_marker_prefix_len("paragraph"), None);
    }

    #[test]
    fn autolinks_inside_emphasis_do_not_corrupt_enclosing_syntax_stack() {
        let bold_auto = "**see <https://vmux.ai> now**";
        assert_eq!(
            live_preview(bold_auto, None, 0),
            "**see <https://vmux.ai> now**"
        );
        assert_eq!(
            live_preview(bold_auto, None, 100),
            "see <https://vmux.ai> now"
        );

        let italic_email = "*<user@vmux.ai>*";
        assert_eq!(live_preview(italic_email, None, 0), "*<user@vmux.ai>*");
        assert_eq!(live_preview(italic_email, None, 100), "<user@vmux.ai>");
    }

    #[test]
    fn formatted_link_labels_preserve_nested_inline_children() {
        let bold_link = "[hello **world**](https://vmux.ai)";
        assert_eq!(live_preview(bold_link, None, 100), "hello world");
        assert_eq!(
            live_preview(bold_link, None, 10),
            "[hello **world**](https://vmux.ai)"
        );

        let code_link = "[run `cargo test`](https://vmux.ai)";
        assert_eq!(live_preview(code_link, None, 100), "run cargo test");

        let image_link = "[click ![alt](pic.png)](https://vmux.ai)";
        assert_eq!(live_preview(image_link, None, 100), "click alt");
    }

    #[test]
    fn wiki_link_pothole_alias_preserves_embedded_pipes() {
        let source = "See [[note|A | B]] here";
        assert_eq!(live_preview(source, None, 0), "See A | B here");
        assert_eq!(live_preview(source, None, 8), "See [[note|A | B]] here");
    }

    #[test]
    fn reference_and_titled_images_preserve_exact_alt_text() {
        let titled = "![alt](pic.png \"x](y\")";
        assert_eq!(live_preview(titled, None, 100), "alt");

        let source = "![alt][ref]\n\n[ref]: pic.png";
        let preview = live_preview(source, None, 100);
        assert_eq!(preview, "alt\n\n[ref]: pic.png");
    }
}
