use pulldown_cmark::{CowStr, Event, Parser, Tag, html};

use crate::MarkdownParser;

pub struct HtmlRenderer;

impl HtmlRenderer {
    pub fn sanitize_link_url(url: &str) -> Option<&str> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Some(trimmed);
        }
        if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return None;
        }
        if trimmed.starts_with('#')
            || (trimmed.starts_with('/') && !trimmed.starts_with("//"))
            || trimmed.starts_with("./")
            || trimmed.starts_with("../")
        {
            return Some(trimmed);
        }
        if let Some((scheme, _)) = trimmed.split_once(':') {
            if scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            {
                let lower = scheme.to_ascii_lowercase();
                if matches!(lower.as_str(), "https" | "http" | "mailto") {
                    return Some(trimmed);
                }
                return None;
            }
        }
        if trimmed.starts_with("//") {
            return None;
        }
        Some(trimmed)
    }

    pub fn sanitize_image_url(url: &str) -> Option<&str> {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return None;
        }
        if (trimmed.starts_with('/') && !trimmed.starts_with("//"))
            || trimmed.starts_with("./")
            || trimmed.starts_with("../")
        {
            return Some(trimmed);
        }
        if let Some((scheme, _)) = trimmed.split_once(':') {
            if scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            {
                let lower = scheme.to_ascii_lowercase();
                if matches!(lower.as_str(), "https" | "http") {
                    return Some(trimmed);
                }
                return None;
            }
        }
        if trimmed.starts_with("//") {
            return None;
        }
        Some(trimmed)
    }

    fn sanitize_event<'a>(event: Event<'a>) -> Event<'a> {
        match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let safe = match Self::sanitize_link_url(&dest_url) {
                    Some(_) => dest_url,
                    None => CowStr::Borrowed(""),
                };
                Event::Start(Tag::Link {
                    link_type,
                    dest_url: safe,
                    title,
                    id,
                })
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let safe = match Self::sanitize_image_url(&dest_url) {
                    Some(_) => dest_url,
                    None => CowStr::Borrowed(""),
                };
                Event::Start(Tag::Image {
                    link_type,
                    dest_url: safe,
                    title,
                    id,
                })
            }
            other => other,
        }
    }

    pub fn render(source: &str) -> String {
        let parser = Parser::new_ext(source, MarkdownParser::base_options())
            .filter(|event| !matches!(event, Event::Html(_) | Event::InlineHtml(_)))
            .map(Self::sanitize_event);
        let mut out = String::new();
        html::push_html(&mut out, parser);
        out
    }

    pub fn render_streaming(source: &str, previous: &str) -> String {
        let stable =
            Self::shared_visible_prefix(&Self::plain_text(previous), &Self::plain_text(source));
        let mut visible_offset = 0;
        let mut word_index = 0;
        let mut events = Vec::new();
        for event in Parser::new_ext(source, MarkdownParser::base_options())
            .filter(|event| !matches!(event, Event::Html(_) | Event::InlineHtml(_)))
            .map(Self::sanitize_event)
        {
            match event {
                Event::Text(text) => {
                    let text = text.to_string();
                    let end = visible_offset + text.len();
                    if end <= stable {
                        events.push(Event::Text(CowStr::Boxed(text.into_boxed_str())));
                    } else {
                        let split = stable.saturating_sub(visible_offset).min(text.len());
                        if split > 0 {
                            events.push(Event::Text(CowStr::Boxed(
                                text[..split].to_string().into_boxed_str(),
                            )));
                        }
                        Self::push_animated_words(&mut events, &text[split..], &mut word_index);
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

    pub fn plain_text(source: &str) -> String {
        let mut visible = String::new();
        for event in Parser::new_ext(source, MarkdownParser::base_options()) {
            match event {
                Event::Text(text) | Event::Code(text) => visible.push_str(&text),
                _ => {}
            }
        }
        visible
    }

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

    fn push_animated_words<'a>(events: &mut Vec<Event<'a>>, text: &str, word_index: &mut usize) {
        let mut start = 0;
        while start < text.len() {
            let whitespace = text[start..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace);
            let end = text[start..]
                .char_indices()
                .skip(1)
                .find(|(_, character)| character.is_whitespace() != whitespace)
                .map(|(index, _)| start + index)
                .unwrap_or(text.len());
            let segment = &text[start..end];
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
}
