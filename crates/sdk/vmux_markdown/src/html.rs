use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};

use crate::{MarkdownParser, MarkdownUrl};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HtmlRenderer {
    options: Options,
}

impl Default for HtmlRenderer {
    fn default() -> Self {
        Self {
            options: MarkdownParser::base_options(),
        }
    }
}

impl HtmlRenderer {
    pub fn render(source: &str) -> String {
        let parser =
            Parser::new_ext(source, Self::default().options).filter_map(MarkdownUrl::filter_event);
        let mut out = String::new();
        html::push_html(&mut out, parser);
        out
    }

    pub fn render_streaming(source: &str, previous: &str) -> String {
        HtmlSource(source).render_streaming(previous)
    }

    pub fn plain_text(source: &str) -> String {
        HtmlSource(source).plain_text()
    }
}

struct HtmlSource<'a>(&'a str);

impl HtmlSource<'_> {
    fn render_streaming(&self, previous: &str) -> String {
        let stable = AnimatedWords::shared_visible_prefix(
            &HtmlSource(previous).plain_text(),
            &self.plain_text(),
        );
        let mut visible_offset = 0;
        let mut word_index = 0;
        let mut metadata_depth = 0usize;
        let mut events = Vec::new();
        for event in Parser::new_ext(self.0, MarkdownParser::base_options())
            .filter_map(MarkdownUrl::filter_event)
        {
            match event {
                Event::Start(Tag::MetadataBlock(_)) => {
                    metadata_depth += 1;
                    events.push(event);
                }
                Event::End(TagEnd::MetadataBlock(_)) => {
                    metadata_depth = metadata_depth.saturating_sub(1);
                    events.push(event);
                }
                Event::Text(_) | Event::Code(_) if metadata_depth > 0 => {
                    events.push(event);
                }
                Event::Text(text) => {
                    let text = text.to_string();
                    let end = visible_offset + text.len();
                    if end <= stable {
                        events.push(Event::Text(CowStr::Boxed(text.into_boxed_str())));
                    } else {
                        let raw = stable.saturating_sub(visible_offset).min(text.len());
                        let split = text.floor_char_boundary(raw);
                        if let Some((prefix, suffix)) = text.split_at_checked(split) {
                            if !prefix.is_empty() {
                                events.push(Event::Text(CowStr::Boxed(prefix.into())));
                            }
                            AnimatedWords(suffix).push(&mut events, &mut word_index);
                        }
                    }
                    visible_offset = end;
                }
                Event::Code(text) => {
                    visible_offset += text.len();
                    events.push(Event::Code(text));
                }
                event => events.push(event),
            }
        }
        let mut out = String::new();
        html::push_html(&mut out, events.into_iter());
        out
    }

    fn plain_text(&self) -> String {
        let mut visible = String::new();
        let mut metadata_depth = 0usize;
        let opts = MarkdownParser::base_options();
        for event in Parser::new_ext(self.0, opts).filter_map(MarkdownUrl::filter_event) {
            match event {
                Event::Start(Tag::MetadataBlock(_)) => metadata_depth += 1,
                Event::End(TagEnd::MetadataBlock(_)) => {
                    metadata_depth = metadata_depth.saturating_sub(1);
                }
                Event::Text(text) | Event::Code(text) if metadata_depth == 0 => {
                    visible.push_str(&text);
                }
                _ => {}
            }
        }
        visible
    }
}

struct AnimatedWords<'a>(&'a str);

impl AnimatedWords<'_> {
    fn shared_visible_prefix(previous: &str, current: &str) -> usize {
        let mut shared = 0;
        for (left, right) in previous.chars().zip(current.chars()) {
            if left != right {
                break;
            }
            shared += left.len_utf8();
        }
        shared
    }

    fn push<'e>(self, events: &mut Vec<Event<'e>>, word_index: &mut usize) {
        let mut start = 0;
        while let Some(rest) = self.0.get(start..)
            && !rest.is_empty()
        {
            let whitespace = rest.chars().next().is_some_and(char::is_whitespace);
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(_, character)| character.is_whitespace() != whitespace)
                .map(|(index, _)| start + index)
                .unwrap_or(self.0.len());
            let segment = self.0.get(start..end).unwrap_or_default();
            if whitespace {
                events.push(Event::Text(CowStr::Boxed(
                    segment.to_string().into_boxed_str(),
                )));
            } else {
                let delay = (*word_index * 35).min(280);
                let opening = format!(
                    "<span class=\"chat-stream-word\" style=\"animation-delay:{delay}ms\">"
                );
                events.push(Event::Html(CowStr::Boxed(opening.into_boxed_str())));
                events.push(Event::Text(CowStr::Boxed(
                    segment.to_string().into_boxed_str(),
                )));
                events.push(Event::Html(CowStr::Borrowed("</span>")));
                *word_index += 1;
            }
            start = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_raw_html_and_animates_only_new_streaming_words() {
        let html = HtmlRenderer::render("Hello <script>alert(1)</script> **world**");
        assert!(!html.contains("<script>"));
        assert!(html.contains("<strong>world</strong>"));

        let streamed = HtmlRenderer::render_streaming("Hello brave world", "Hello ");
        assert_eq!(streamed.matches("chat-stream-word").count(), 2);
        assert!(streamed.contains("Hello "));
        assert!(streamed.contains("brave"));
        assert!(streamed.contains("world"));

        let stable = HtmlRenderer::render_streaming("One two three", "One two");
        assert_eq!(stable.matches("chat-stream-word").count(), 1);
    }

    #[test]
    fn extracts_plain_text_using_shared_options() {
        assert_eq!(
            HtmlRenderer::plain_text("## Final **answer** with ~~strike~~ and `code`"),
            "Final answer with strike and code"
        );
    }

    #[test]
    fn neutralizes_unsafe_link_and_image_schemes() {
        let rendered = HtmlRenderer::render(
            "[xss](javascript:alert(1)) [vmux](vmux://terminal/) [safe](https://example.com) ![img](javascript:alert(2))",
        );
        assert!(!rendered.contains("javascript:"));
        assert!(!rendered.contains("vmux://"));
        assert!(rendered.contains("https://example.com"));

        let streamed = HtmlRenderer::render_streaming("[click](JaVaScRiPt:alert(1))", "");
        assert!(!streamed.to_ascii_lowercase().contains("javascript:"));
    }

    #[test]
    fn streaming_multibyte_markdown_never_panics_on_char_boundaries() {
        let html = HtmlRenderer::render_streaming("~~a~~ テストです", "~~a~~ テスト");
        assert!(html.contains("<del>a</del>"));
        assert!(html.contains("テスト"));
        let table = HtmlRenderer::render_streaming(
            "| 列 |\n| --- |\n| 日本語テキスト |",
            "| 列 |\n| --- |\n| 日本語 |",
        );
        assert!(table.contains("日本語"));
    }
}
