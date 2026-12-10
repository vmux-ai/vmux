use pulldown_cmark::{CodeBlockKind, CowStr, Event, Parser, Tag, TagEnd, html};

use crate::{HtmlRenderer, MarkdownParser, MarkdownUrl, RichLinkLabel, TextUrlParts};

pub struct RichHtml<'a> {
    source: &'a str,
    copy_label: &'a str,
}

impl<'a> RichHtml<'a> {
    pub const fn new(source: &'a str, copy_label: &'a str) -> Self {
        Self { source, copy_label }
    }

    pub fn render(self) -> String {
        let events: Vec<Event<'_>> = Parser::new_ext(self.source, MarkdownParser::base_options())
            .filter_map(MarkdownUrl::filter_event)
            .collect();
        let decorated = RichEventDecorator {
            copy_label: self.copy_label,
        }
        .apply(events);
        let mut out = String::new();
        html::push_html(&mut out, decorated.into_iter());
        out
    }

    pub fn render_streaming(self, previous: &str) -> String {
        let events = RichStream(self.source).events(previous);
        let decorated = RichEventDecorator {
            copy_label: self.copy_label,
        }
        .apply(events);
        let mut out = String::new();
        html::push_html(&mut out, decorated.into_iter());
        out
    }
}

struct RichStream<'a>(&'a str);

impl<'a> RichStream<'a> {
    fn events(self, previous: &str) -> Vec<Event<'a>> {
        let stable = Self::shared_prefix(
            &HtmlRenderer::plain_text(previous),
            &HtmlRenderer::plain_text(self.0),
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
                Event::Text(_) | Event::Code(_) if metadata_depth > 0 => events.push(event),
                Event::Text(text) => {
                    let text = text.to_string();
                    let end = visible_offset + text.len();
                    if end <= stable {
                        events.push(Event::Text(CowStr::Boxed(text.into_boxed_str())));
                    } else {
                        let split = text.floor_char_boundary(
                            stable.saturating_sub(visible_offset).min(text.len()),
                        );
                        if let Some((prefix, suffix)) = text.split_at_checked(split) {
                            if !prefix.is_empty() {
                                events.push(Event::Text(CowStr::Boxed(prefix.into())));
                            }
                            Self::push_words(&mut events, suffix, &mut word_index);
                        }
                    }
                    visible_offset = end;
                }
                Event::Code(text) => {
                    visible_offset += text.len();
                    events.push(Event::Code(text));
                }
                other => events.push(other),
            }
        }
        events
    }

    fn shared_prefix(previous: &str, current: &str) -> usize {
        let mut shared = 0;
        for (left, right) in previous.chars().zip(current.chars()) {
            if left != right {
                break;
            }
            shared += left.len_utf8();
        }
        shared
    }

    fn push_words<'e>(events: &mut Vec<Event<'e>>, text: &str, word_index: &mut usize) {
        let mut start = 0;
        while let Some(rest) = text.get(start..)
            && !rest.is_empty()
        {
            let whitespace = rest.chars().next().is_some_and(char::is_whitespace);
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(_, ch)| ch.is_whitespace() != whitespace)
                .map(|(idx, _)| start + idx)
                .unwrap_or(text.len());
            let segment = text.get(start..end).unwrap_or_default();
            if whitespace {
                events.push(Event::Text(CowStr::Boxed(
                    segment.to_string().into_boxed_str(),
                )));
            } else {
                let delay = (*word_index * 35).min(280);
                let open = format!(
                    "<span class=\"chat-stream-word\" style=\"animation-delay:{delay}ms\">"
                );
                events.push(Event::Html(CowStr::Boxed(open.into_boxed_str())));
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

struct RichAttr<'a>(&'a str);

impl RichAttr<'_> {
    fn escaped(self) -> String {
        self.0
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    fn push_chip<'e>(self, out: &mut Vec<Event<'e>>, favicon: &str) {
        let href = self.escaped();
        let fav = RichAttr(favicon).escaped();
        let opening = format!(
            "<a class=\"chat-url-chip\" href=\"{href}\" title=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"chat-url-favicon\" src=\"{fav}\" alt=\"\" loading=\"lazy\" decoding=\"async\"><span class=\"chat-url-label\">"
        );
        out.push(Event::Html(CowStr::Boxed(opening.into_boxed_str())));
    }
}

struct RichEventDecorator<'a> {
    copy_label: &'a str,
}

impl RichEventDecorator<'_> {
    fn apply<'e>(&self, events: Vec<Event<'e>>) -> Vec<Event<'e>> {
        let mut out = Vec::with_capacity(events.len() + 16);
        let copy = RichAttr(self.copy_label).escaped();
        let mut index = 0;
        let mut in_fenced = false;
        let mut in_code = false;
        while index < events.len() {
            match &events[index] {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    let lang = info.split_whitespace().next().unwrap_or_default().trim();
                    let lang_html = if lang.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "<span class=\"chat-code-lang\">{}</span>",
                            RichAttr(lang).escaped()
                        )
                    };
                    let header = format!(
                        "<div class=\"chat-code-block\"><div class=\"chat-code-bar\">{lang_html}<button type=\"button\" class=\"chat-code-copy\" data-vmux-copy-code=\"1\" title=\"{copy}\" aria-label=\"{copy}\">{copy}</button></div>"
                    );
                    out.push(Event::Html(CowStr::Boxed(header.into_boxed_str())));
                    out.push(events[index].clone());
                    in_fenced = true;
                    in_code = true;
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    out.push(events[index].clone());
                    in_code = true;
                }
                Event::End(TagEnd::CodeBlock) => {
                    out.push(events[index].clone());
                    if in_fenced {
                        out.push(Event::Html(CowStr::Borrowed("</div>")));
                        in_fenced = false;
                    }
                    in_code = false;
                }
                Event::Text(text)
                    if !in_code && (text.contains("https://") || text.contains("http://")) =>
                {
                    for (is_url, part) in TextUrlParts(text.as_ref()).split() {
                        if is_url
                            && let Some(safe) = MarkdownUrl(part).sanitize_link()
                            && let (Some(fav), Some(compact)) = (
                                RichLinkLabel(safe).favicon_url(),
                                RichLinkLabel(safe).compact_title(),
                            )
                        {
                            RichAttr(safe).push_chip(&mut out, &fav);
                            out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
                            out.push(Event::Html(CowStr::Borrowed("</span></a>")));
                        } else {
                            out.push(Event::Text(CowStr::Boxed(
                                part.to_string().into_boxed_str(),
                            )));
                        }
                    }
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let dest = dest_url.as_ref();
                    if let (Some(fav), Some(compact)) = (
                        RichLinkLabel(dest).favicon_url(),
                        RichLinkLabel(dest).compact_title(),
                    ) {
                        let mut end = index + 1;
                        let mut raw_text = String::new();
                        let mut simple = true;
                        while end < events.len() {
                            match &events[end] {
                                Event::End(TagEnd::Link) => break,
                                Event::Text(t) => raw_text.push_str(t),
                                _ => simple = false,
                            }
                            end += 1;
                        }
                        RichAttr(dest).push_chip(&mut out, &fav);
                        let is_raw = simple
                            && (raw_text.trim() == dest
                                || raw_text.trim().trim_end_matches('/')
                                    == dest.trim_end_matches('/'));
                        if is_raw {
                            out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
                        } else {
                            for inner in &events[(index + 1)..end.min(events.len())] {
                                out.push(inner.clone());
                            }
                        }
                        out.push(Event::Html(CowStr::Borrowed("</span></a>")));
                        index = (end + 1).min(events.len());
                        continue;
                    }
                    out.push(events[index].clone());
                }
                _ => out.push(events[index].clone()),
            }
            index += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_renderer_decorates_external_links_with_favicon_chips_and_code_blocks_with_copy() {
        let html = RichHtml::new(
            "See https://github.com/vmux-ai/vmux/pull/1671 and [Docs](https://docs.rs/bevy)\n\n```rust\nfn main() {}\n```",
            "Copy",
        )
        .render();
        assert!(html.contains("chat-url-chip"), "{html}");
        assert!(html.contains("chat-url-favicon"), "{html}");
        assert!(
            html.contains("google.com/s2/favicons?domain=github.com"),
            "{html}"
        );
        assert!(html.contains("vmux#1671"), "{html}");
        assert!(html.contains("Docs"), "{html}");
        assert!(html.contains("chat-code-block"), "{html}");
        assert!(html.contains("chat-code-lang\">rust</span>"), "{html}");
        assert!(html.contains("data-vmux-copy-code=\"1\""), "{html}");

        let unsafe_html = RichHtml::new("[x](javascript:alert(1))", "Copy").render();
        assert!(!unsafe_html.contains("javascript:"));
        assert!(!unsafe_html.contains("chat-url-chip"));
    }
}
