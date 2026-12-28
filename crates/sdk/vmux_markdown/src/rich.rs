use pulldown_cmark::{CodeBlockKind, CowStr, Event, Parser, Tag, TagEnd, html};

use crate::map::{MapHtmlRenderer, MapStop};
use crate::{HtmlRenderer, MarkdownParser, MarkdownUrl, RichLinkLabel, TextUrlParts};

pub struct RichHtml<'a> {
    source: &'a str,
    copy_label: &'a str,
    app_scheme: &'a str,
    map_title: &'a str,
    map_open_label: &'a str,
}

impl<'a> RichHtml<'a> {
    pub const fn new(source: &'a str, copy_label: &'a str, app_scheme: &'a str) -> Self {
        Self {
            source,
            copy_label,
            app_scheme,
            map_title: "Route Map",
            map_open_label: "Map",
        }
    }

    pub const fn with_map_labels(mut self, title: &'a str, open_label: &'a str) -> Self {
        self.map_title = title;
        self.map_open_label = open_label;
        self
    }

    pub fn render(self) -> String {
        let events: Vec<Event<'_>> = Parser::new_ext(self.source, MarkdownParser::base_options())
            .filter_map(MarkdownUrl::filter_event)
            .collect();
        let decorated = RichEventDecorator {
            copy_label: self.copy_label,
            app_scheme: self.app_scheme,
            map_title: self.map_title,
            map_open_label: self.map_open_label,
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
            app_scheme: self.app_scheme,
            map_title: self.map_title,
            map_open_label: self.map_open_label,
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

#[derive(Clone, Copy)]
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

    fn push_link_chip<'e>(
        self,
        events: &[Event<'e>],
        start: usize,
        app_scheme: &str,
        out: &mut Vec<Event<'e>>,
    ) -> Option<usize> {
        let (fav, compact) = (
            RichLinkLabel(self.0).favicon_url(app_scheme)?,
            RichLinkLabel(self.0).compact_title(app_scheme)?,
        );
        let mut end = start + 1;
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
        self.push_chip(out, &fav);
        let is_raw = simple
            && (raw_text.trim() == self.0
                || raw_text.trim().trim_end_matches('/') == self.0.trim_end_matches('/'));
        if is_raw {
            out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
        } else {
            for inner in &events[(start + 1)..end.min(events.len())] {
                out.push(inner.clone());
            }
        }
        out.push(Event::Html(CowStr::Borrowed("</span></a>")));
        Some((end + 1).min(events.len()))
    }

    fn push_text_chips<'e>(self, app_scheme: &str, out: &mut Vec<Event<'e>>) {
        for (is_url, part) in TextUrlParts(self.0).split(app_scheme) {
            if is_url
                && let Some(safe) = MarkdownUrl(part).sanitize_link()
                && let (Some(fav), Some(compact)) = (
                    RichLinkLabel(safe).favicon_url(app_scheme),
                    RichLinkLabel(safe).compact_title(app_scheme),
                )
            {
                RichAttr(safe).push_chip(out, &fav);
                out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
                out.push(Event::Html(CowStr::Borrowed("</span></a>")));
            } else {
                out.push(Event::Text(CowStr::Boxed(
                    part.to_string().into_boxed_str(),
                )));
            }
        }
    }
    fn push_code_header<'e>(self, copy: &str, out: &mut Vec<Event<'e>>) {
        let lang_html = if self.0.is_empty() {
            String::new()
        } else {
            format!("<span class=\"chat-code-lang\">{}</span>", self.escaped())
        };
        let header = format!(
            "<div class=\"chat-code-block\"><div class=\"chat-code-bar\">{lang_html}<button type=\"button\" class=\"chat-code-copy\" data-vmux-copy-code=\"1\" title=\"{copy}\" aria-label=\"{copy}\">{copy}</button></div>"
        );
        out.push(Event::Html(CowStr::Boxed(header.into_boxed_str())));
    }
}

struct RichEventDecorator<'a> {
    copy_label: &'a str,
    app_scheme: &'a str,
    map_title: &'a str,
    map_open_label: &'a str,
}

impl RichEventDecorator<'_> {
    fn try_map_block<'e>(&self, events: &[Event<'e>], start: usize) -> Option<(String, usize)> {
        let mut body = String::new();
        for (offset, event) in events.iter().enumerate().skip(start + 1) {
            match event {
                Event::End(TagEnd::CodeBlock) => {
                    let stops = MapStop::parse_block(&body);
                    if stops.is_empty() {
                        return None;
                    }
                    let renderer = MapHtmlRenderer {
                        title: self.map_title,
                        open_label: self.map_open_label,
                        tile_scheme: self.app_scheme,
                    };
                    return Some((renderer.render(&stops), offset + 1));
                }
                Event::Text(text) => body.push_str(text),
                _ => {}
            }
        }
        None
    }

    fn apply<'e>(&self, events: Vec<Event<'e>>) -> Vec<Event<'e>> {
        let mut out = Vec::with_capacity(events.len() + 16);
        let copy = RichAttr(self.copy_label).escaped();
        let (mut index, mut in_fenced, mut in_code) = (0, false, false);
        let (mut link_depth, mut image_depth) = (0usize, 0usize);
        while index < events.len() {
            match &events[index] {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    let lang = info.split_whitespace().next().unwrap_or_default().trim();
                    if MapStop::is_map_lang(lang)
                        && let Some((map_html, next_index)) = self.try_map_block(&events, index)
                    {
                        out.push(Event::Html(CowStr::Boxed(map_html.into_boxed_str())));
                        index = next_index;
                        continue;
                    }
                    RichAttr(lang).push_code_header(&copy, &mut out);
                    out.push(events[index].clone());
                    (in_fenced, in_code) = (true, true);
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
                Event::Start(Tag::Image { .. }) => {
                    image_depth += 1;
                    out.push(events[index].clone());
                }
                Event::End(TagEnd::Image) => {
                    image_depth = image_depth.saturating_sub(1);
                    out.push(events[index].clone());
                }
                Event::Text(text)
                    if !in_code
                        && link_depth == 0
                        && image_depth == 0
                        && (text.contains("https://") || text.contains("http://")) =>
                {
                    RichAttr(text.as_ref()).push_text_chips(self.app_scheme, &mut out);
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if link_depth == 0
                        && image_depth == 0
                        && let Some(next_index) = RichAttr(dest_url.as_ref()).push_link_chip(
                            &events,
                            index,
                            self.app_scheme,
                            &mut out,
                        )
                    {
                        index = next_index;
                        continue;
                    }
                    link_depth += 1;
                    out.push(events[index].clone());
                }
                Event::End(TagEnd::Link) => {
                    link_depth = link_depth.saturating_sub(1);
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
            "app",
        )
        .render();
        assert!(html.contains("chat-url-chip"), "{html}");
        assert!(html.contains("chat-url-favicon"), "{html}");
        assert!(html.contains("app://favicon/host/github.com.png"), "{html}");
        assert!(html.contains("vmux#1671"), "{html}");
        assert!(html.contains("Docs"), "{html}");
        assert!(html.contains("chat-code-block"), "{html}");
        assert!(html.contains("chat-code-lang\">rust</span>"), "{html}");
        assert!(html.contains("data-vmux-copy-code=\"1\""), "{html}");

        let unsafe_html = RichHtml::new("[x](javascript:alert(1))", "Copy", "app").render();
        assert!(!unsafe_html.contains("javascript:"));
        assert!(!unsafe_html.contains("chat-url-chip"));
    }

    #[test]
    fn rich_renderer_renders_fenced_map_blocks_and_escapes_html() {
        let md = "```map\nDay 1 | Baixa <script> | 38.7107, -9.1390 | Walk <b>now</b>\nDay 2 | Belem | 38.6916, -9.2160 | Tower\n```";
        let html = RichHtml::new(md, "Copy", "app")
            .with_map_labels("Route Map", "Open")
            .render();
        assert!(html.contains("chat-map-card"), "{html}");
        assert!(html.contains("app://map/tiles/light/"), "{html}");
        assert!(html.contains("app://map/tiles/dark/"), "{html}");
        assert!(html.contains("<polyline"), "{html}");
        assert!(html.contains("Baixa &lt;script&gt;"), "{html}");
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("openstreetmap.org/?mlat=38.71070"), "{html}");
    }
}
