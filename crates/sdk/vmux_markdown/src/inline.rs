use offset::{ListMarkerPrefix, RenderedOffset};
use syntax::SyntaxParser;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InlineSource<'a> {
    pub source: &'a str,
    pub heading_level: Option<u8>,
    pub target: u32,
}

impl From<InlineSource<'_>> for Vec<InlineSpanNode> {
    fn from(input: InlineSource<'_>) -> Self {
        Self::from(SyntaxParser {
            source: input.source,
            heading_level: input.heading_level,
        })
    }
}

impl From<InlineSource<'_>> for u32 {
    fn from(input: InlineSource<'_>) -> Self {
        Self::from(RenderedOffset {
            source: input.source,
            target: input.target,
        })
    }
}

impl From<InlineSource<'_>> for Option<(usize, usize)> {
    fn from(input: InlineSource<'_>) -> Self {
        Self::from(ListMarkerPrefix(input.source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live_preview(source: &str, heading_level: Option<u8>, caret: u32) -> String {
        let chars: Vec<char> = source.chars().collect();
        let nodes = Vec::<InlineSpanNode>::from(InlineSource {
            source,
            heading_level,
            target: 0,
        });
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
            let mapped = u32::from(InlineSource {
                source,
                heading_level: None,
                target,
            });
            assert!(mapped as usize <= source.chars().count());
        }
        assert_eq!(
            u32::from(InlineSource {
                source,
                heading_level: None,
                target: 2,
            }),
            3
        );
        assert_eq!(
            u32::from(InlineSource {
                source,
                heading_level: None,
                target: 4,
            }),
            5
        );
    }

    #[test]
    fn list_prefix_uses_markdown_parser() {
        let list_prefix = |source| {
            Option::<(usize, usize)>::from(InlineSource {
                source,
                ..Default::default()
            })
        };
        assert_eq!(list_prefix("- item"), Some((0, 2)));
        assert_eq!(list_prefix("  12. item"), Some((2, 6)));
        assert_eq!(list_prefix("- [ ] task"), Some((0, 6)));
        assert_eq!(list_prefix("  * [x] done"), Some((2, 8)));
        assert_eq!(list_prefix("paragraph"), None);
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
        assert_eq!(preview, "alt  [ref]: pic.png");
    }
}
