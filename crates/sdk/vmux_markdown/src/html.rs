use pulldown_cmark::{CowStr, Event, Parser, Tag, TagEnd, html};

use crate::Parser as MarkdownParser;
use crate::url::FilteredEvent;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HtmlRenderer<'a> {
    pub source: &'a str,
    pub previous: Option<&'a str>,
    pub plain_text: bool,
}

impl From<HtmlRenderer<'_>> for String {
    fn from(renderer: HtmlRenderer<'_>) -> Self {
        if renderer.plain_text {
            let mut visible = Self::new();
            let mut metadata_depth = 0usize;
            for event in Parser::new_ext(renderer.source, MarkdownParser::BASE_OPTIONS)
                .filter_map(|event| Option::from(FilteredEvent(event)))
            {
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
            return visible;
        }
        if let Some(previous) = renderer.previous {
            return Self::from(HtmlSource {
                source: renderer.source,
                previous,
            });
        }
        let parser = Parser::new_ext(renderer.source, MarkdownParser::BASE_OPTIONS)
            .filter_map(|event| Option::from(FilteredEvent(event)));
        let mut out = Self::new();
        html::push_html(&mut out, parser);
        out
    }
}

struct HtmlSource<'a> {
    source: &'a str,
    previous: &'a str,
}

impl From<HtmlSource<'_>> for String {
    fn from(input: HtmlSource<'_>) -> Self {
        let prev_plain = Self::from(HtmlRenderer {
            source: input.previous,
            previous: None,
            plain_text: true,
        });
        let curr_plain = Self::from(HtmlRenderer {
            source: input.source,
            previous: None,
            plain_text: true,
        });
        let mut stable = 0;
        for (left, right) in prev_plain.chars().zip(curr_plain.chars()) {
            if left != right {
                break;
            }
            stable += left.len_utf8();
        }
        let mut visible_offset = 0;
        let mut word_index = 0usize;
        let mut metadata_depth = 0usize;
        let mut events = Vec::new();
        for event in Parser::new_ext(input.source, MarkdownParser::BASE_OPTIONS)
            .filter_map(|event| Option::from(FilteredEvent(event)))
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
                Event::Text(_) | Event::Code(_) if metadata_depth > 0 => events.push(event),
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
                            let mut start = 0;
                            while let Some(rest) = suffix.get(start..)
                                && !rest.is_empty()
                            {
                                let ws = rest.chars().next().is_some_and(char::is_whitespace);
                                let seg_end = rest
                                    .char_indices()
                                    .skip(1)
                                    .find(|(_, ch)| ch.is_whitespace() != ws)
                                    .map(|(idx, _)| start + idx)
                                    .unwrap_or(suffix.len());
                                let segment = suffix.get(start..seg_end).unwrap_or_default();
                                if ws {
                                    events.push(Event::Text(CowStr::Boxed(
                                        segment.to_string().into_boxed_str(),
                                    )));
                                } else {
                                    let delay = (word_index * 35).min(280);
                                    let open = format!(
                                        "<span class=\"chat-stream-word\" style=\"animation-delay:{delay}ms\">"
                                    );
                                    events.push(Event::Html(CowStr::Boxed(open.into_boxed_str())));
                                    events.push(Event::Text(CowStr::Boxed(
                                        segment.to_string().into_boxed_str(),
                                    )));
                                    events.push(Event::Html(CowStr::Borrowed("</span>")));
                                    word_index += 1;
                                }
                                start = seg_end;
                            }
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
        let mut out = Self::new();
        html::push_html(&mut out, events.into_iter());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_raw_html_and_animates_only_new_streaming_words() {
        let html = String::from(HtmlRenderer {
            source: "Hello <script>alert(1)</script> **world**",
            ..Default::default()
        });
        assert!(!html.contains("<script>"));
        assert!(html.contains("<strong>world</strong>"));

        let streamed = String::from(HtmlRenderer {
            source: "Hello brave world",
            previous: Some("Hello "),
            plain_text: false,
        });
        assert_eq!(streamed.matches("chat-stream-word").count(), 2);
        assert!(streamed.contains("Hello "));
        assert!(streamed.contains("brave"));
        assert!(streamed.contains("world"));

        let stable = String::from(HtmlRenderer {
            source: "One two three",
            previous: Some("One two"),
            plain_text: false,
        });
        assert_eq!(stable.matches("chat-stream-word").count(), 1);
    }

    #[test]
    fn extracts_plain_text_using_shared_options() {
        assert_eq!(
            String::from(HtmlRenderer {
                source: "## Final **answer** with ~~strike~~ and `code`",
                previous: None,
                plain_text: true,
            }),
            "Final answer with strike and code"
        );
    }

    #[test]
    fn neutralizes_unsafe_link_and_image_schemes() {
        let rendered = String::from(HtmlRenderer {
            source: "[xss](javascript:alert(1)) [vmux](vmux://terminal/) [safe](https://example.com) ![img](javascript:alert(2))",
            ..Default::default()
        });
        assert!(!rendered.contains("javascript:"));
        assert!(!rendered.contains("vmux://"));
        assert!(rendered.contains("https://example.com"));

        let streamed = String::from(HtmlRenderer {
            source: "[click](JaVaScRiPt:alert(1))",
            previous: Some(""),
            plain_text: false,
        });
        assert!(!streamed.to_ascii_lowercase().contains("javascript:"));
    }

    #[test]
    fn streaming_multibyte_markdown_never_panics_on_char_boundaries() {
        let html = String::from(HtmlRenderer {
            source: "~~a~~ テストです",
            previous: Some("~~a~~ テスト"),
            plain_text: false,
        });
        assert!(html.contains("<del>a</del>"));
        assert!(html.contains("テスト"));
        let table = String::from(HtmlRenderer {
            source: "| 列 |\n| --- |\n| 日本語テキスト |",
            previous: Some("| 列 |\n| --- |\n| 日本語 |"),
            plain_text: false,
        });
        assert!(table.contains("日本語"));
    }
}
