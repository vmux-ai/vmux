use std::fmt;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Parser, Tag, TagEnd, html};

use crate::map::{MapHtmlRenderer, MapStop};
use crate::url::{ExternalHost, FilteredEvent};
use crate::{HtmlRenderer, Parser as MarkdownParser, RichLinkLabel, TextUrlParts, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RichHtml<'a> {
    pub source: &'a str,
    pub previous: Option<&'a str>,
    pub copy_label: &'a str,
    pub app_scheme: &'a str,
    pub map_title: &'a str,
    pub map_open_label: &'a str,
}

impl Default for RichHtml<'_> {
    fn default() -> Self {
        Self {
            source: "",
            previous: None,
            copy_label: "",
            app_scheme: "",
            map_title: "Route Map",
            map_open_label: "Map",
        }
    }
}

impl From<RichHtml<'_>> for String {
    fn from(rich: RichHtml<'_>) -> Self {
        let events: Vec<Event<'_>> = match rich.previous {
            Some(previous) => Vec::from(RichStream {
                source: rich.source,
                previous,
            }),
            None => Parser::new_ext(rich.source, MarkdownParser::BASE_OPTIONS)
                .filter_map(|event| Option::from(FilteredEvent(event)))
                .collect(),
        };
        let decorated = Vec::from(RichLinkChips {
            app_scheme: rich.app_scheme,
            events: Vec::from(RichEventDecorator {
                copy_label: rich.copy_label,
                app_scheme: rich.app_scheme,
                map_title: rich.map_title,
                map_open_label: rich.map_open_label,
                events,
            }),
        });
        let mut out = Self::new();
        html::push_html(&mut out, decorated.into_iter());
        out
    }
}

struct RichStream<'a> {
    source: &'a str,
    previous: &'a str,
}

impl<'a> From<RichStream<'a>> for Vec<Event<'a>> {
    fn from(stream: RichStream<'a>) -> Self {
        let prev_plain = String::from(HtmlRenderer {
            source: stream.previous,
            previous: None,
            plain_text: true,
        });
        let curr_plain = String::from(HtmlRenderer {
            source: stream.source,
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
        let mut events = Self::new();
        for event in Parser::new_ext(stream.source, MarkdownParser::BASE_OPTIONS)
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
                        let split = text.floor_char_boundary(
                            stable.saturating_sub(visible_offset).min(text.len()),
                        );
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
                other => events.push(other),
            }
        }
        events
    }
}

#[derive(Clone, Copy)]
struct RichAttr<'a>(&'a str);

impl fmt::Display for RichAttr<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for ch in self.0.chars() {
            match ch {
                '&' => f.write_str("&amp;")?,
                '"' => f.write_str("&quot;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                other => f.write_str(other.encode_utf8(&mut [0u8; 4]))?,
            }
        }
        Ok(())
    }
}

struct RichEventDecorator<'a, 'e> {
    copy_label: &'a str,
    app_scheme: &'a str,
    map_title: &'a str,
    map_open_label: &'a str,
    events: Vec<Event<'e>>,
}

impl<'e> From<RichEventDecorator<'_, 'e>> for Vec<Event<'e>> {
    fn from(decorator: RichEventDecorator<'_, 'e>) -> Self {
        let events = decorator.events;
        let mut out = Self::with_capacity(events.len() + 16);
        let copy = RichAttr(decorator.copy_label);
        let (mut index, mut in_fenced) = (0, false);
        while index < events.len() {
            match &events[index] {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    let lang = info.split_whitespace().next().unwrap_or_default().trim();
                    if matches!(
                        lang.trim().to_ascii_lowercase().as_str(),
                        "map" | "itinerary" | "route"
                    ) {
                        let mut body = String::new();
                        let mut matched_map = None;
                        for (offset, event) in events.iter().enumerate().skip(index + 1) {
                            match event {
                                Event::End(TagEnd::CodeBlock) => {
                                    let stops: Vec<_> = body
                                        .lines()
                                        .filter_map(|line| MapStop::try_from(line).ok())
                                        .collect();
                                    if !stops.is_empty() {
                                        let map_html = String::from(MapHtmlRenderer {
                                            title: decorator.map_title,
                                            open_label: decorator.map_open_label,
                                            tile_scheme: decorator.app_scheme,
                                            stops: &stops,
                                        });
                                        matched_map = Some((map_html, offset + 1));
                                    }
                                    break;
                                }
                                Event::Text(text) => body.push_str(text),
                                _ => {}
                            }
                        }
                        if let Some((map_html, next_index)) = matched_map {
                            out.push(Event::Html(CowStr::Boxed(map_html.into_boxed_str())));
                            index = next_index;
                            continue;
                        }
                    }
                    let lang_html = if lang.is_empty() {
                        String::new()
                    } else {
                        format!("<span class=\"chat-code-lang\">{}</span>", RichAttr(lang))
                    };
                    let header = format!(
                        "<div class=\"chat-code-block\"><div class=\"chat-code-bar\">{lang_html}<button type=\"button\" class=\"chat-code-copy\" data-vmux-copy-code=\"1\" title=\"{copy}\" aria-label=\"{copy}\">{copy}</button></div>"
                    );
                    out.push(Event::Html(CowStr::Boxed(header.into_boxed_str())));
                    out.push(events[index].clone());
                    in_fenced = true;
                }
                Event::End(TagEnd::CodeBlock) => {
                    out.push(events[index].clone());
                    if in_fenced {
                        out.push(Event::Html(CowStr::Borrowed("</div>")));
                        in_fenced = false;
                    }
                }
                _ => out.push(events[index].clone()),
            }
            index += 1;
        }
        out
    }
}

struct RichLinkChips<'a, 'e> {
    app_scheme: &'a str,
    events: Vec<Event<'e>>,
}

impl<'e> From<RichLinkChips<'_, 'e>> for Vec<Event<'e>> {
    fn from(input: RichLinkChips<'_, 'e>) -> Self {
        let events = input.events;
        let app_scheme = input.app_scheme;
        let mut out = Self::with_capacity(events.len() + 16);
        let (mut index, mut in_code, mut link_depth, mut image_depth) = (0, false, 0usize, 0usize);
        let resolve_chip = |url: &str| {
            let fav = String::try_from(ExternalHost { url, app_scheme }).ok()?;
            let compact = String::try_from(RichLinkLabel { url, app_scheme }).ok()?;
            Some((fav, compact))
        };
        let push_chip = |out: &mut Self, raw_href: &str, fav: &str| {
            let (href, fav) = (RichAttr(raw_href), RichAttr(fav));
            let open = format!(
                "<a class=\"chat-url-chip\" href=\"{href}\" title=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"chat-url-favicon\" src=\"{fav}\" alt=\"\" loading=\"lazy\" decoding=\"async\"><span class=\"chat-url-label\">"
            );
            out.push(Event::Html(CowStr::Boxed(open.into_boxed_str())));
        };
        while index < events.len() {
            match &events[index] {
                Event::Text(text)
                    if !in_code
                        && link_depth == 0
                        && image_depth == 0
                        && (text.contains("https://") || text.contains("http://")) =>
                {
                    for (is_url, part) in Vec::from(TextUrlParts {
                        text: text.as_ref(),
                        app_scheme,
                    }) {
                        if is_url
                            && let Ok(safe) = <&str>::try_from(Url(part))
                            && let Some((fav, compact)) = resolve_chip(safe)
                        {
                            push_chip(&mut out, safe, &fav);
                            out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
                            out.push(Event::Html(CowStr::Borrowed("</span></a>")));
                        } else {
                            out.push(Event::Text(CowStr::Boxed(part.into())));
                        }
                    }
                    index += 1;
                    continue;
                }
                Event::Start(Tag::Link { dest_url, .. }) if link_depth == 0 && image_depth == 0 => {
                    if let Some((fav, compact)) = resolve_chip(dest_url.as_ref()) {
                        let (mut end, mut raw_text, mut simple) = (index + 1, String::new(), true);
                        while end < events.len() {
                            match &events[end] {
                                Event::End(TagEnd::Link) => break,
                                Event::Text(t) => raw_text.push_str(t),
                                _ => simple = false,
                            }
                            end += 1;
                        }
                        push_chip(&mut out, dest_url.as_ref(), &fav);
                        let trimmed = raw_text.trim();
                        let is_raw = simple
                            && (trimmed == dest_url.as_ref()
                                || trimmed.trim_end_matches('/') == dest_url.trim_end_matches('/'));
                        if is_raw {
                            out.push(Event::Text(CowStr::Boxed(compact.into_boxed_str())));
                        } else {
                            out.extend(events[(index + 1)..end.min(events.len())].iter().cloned());
                        }
                        out.push(Event::Html(CowStr::Borrowed("</span></a>")));
                        index = (end + 1).min(events.len());
                        continue;
                    }
                    link_depth += 1;
                }
                Event::Start(Tag::CodeBlock(_)) => in_code = true,
                Event::End(TagEnd::CodeBlock) => in_code = false,
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(TagEnd::Image) => image_depth = image_depth.saturating_sub(1),
                Event::Start(Tag::Link { .. }) => link_depth += 1,
                Event::End(TagEnd::Link) => link_depth = link_depth.saturating_sub(1),
                _ => {}
            }
            out.push(events[index].clone());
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
        let html = String::from(RichHtml {
            source: "See https://github.com/vmux-ai/vmux/pull/1671 and [Docs](https://docs.rs/bevy)\n\n```rust\nfn main() {}\n```",
            copy_label: "Copy",
            app_scheme: "app",
            ..Default::default()
        });
        assert!(html.contains("chat-url-chip"), "{html}");
        assert!(html.contains("chat-url-favicon"), "{html}");
        assert!(html.contains("app://favicon/host/github.com.png"), "{html}");
        assert!(html.contains("vmux#1671"), "{html}");
        assert!(html.contains("Docs"), "{html}");
        assert!(html.contains("chat-code-block"), "{html}");
        assert!(html.contains("chat-code-lang\">rust</span>"), "{html}");
        assert!(html.contains("data-vmux-copy-code=\"1\""), "{html}");

        let unsafe_html = String::from(RichHtml {
            source: "[x](javascript:alert(1))",
            copy_label: "Copy",
            app_scheme: "app",
            ..Default::default()
        });
        assert!(!unsafe_html.contains("javascript:"));
        assert!(!unsafe_html.contains("chat-url-chip"));
    }

    #[test]
    fn rich_renderer_renders_fenced_map_blocks_and_escapes_html() {
        let md = "```map\nDay 1 | Baixa <script> | 38.7107, -9.1390 | Walk <b>now</b>\nDay 2 | Belem | 38.6916, -9.2160 | Tower\n```";
        let html = String::from(RichHtml {
            source: md,
            copy_label: "Copy",
            app_scheme: "app",
            map_title: "Route Map",
            map_open_label: "Open",
            ..Default::default()
        });
        assert!(html.contains("chat-map-card"), "{html}");
        assert!(html.contains("app://map/tiles/light/"), "{html}");
        assert!(html.contains("app://map/tiles/dark/"), "{html}");
        assert!(html.contains("<polyline"), "{html}");
        assert!(html.contains("Baixa &lt;script&gt;"), "{html}");
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("openstreetmap.org/?mlat=38.71070"), "{html}");
    }
}
