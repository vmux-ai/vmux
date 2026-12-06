#[cfg(feature = "html")]
use pulldown_cmark::{CowStr, Event, Tag};

pub struct MarkdownUrl<'a>(pub &'a str);

impl<'a> MarkdownUrl<'a> {
    pub fn sanitize_link(self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        if trimmed.is_empty() {
            return Some(trimmed);
        }
        if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) || trimmed.starts_with("//") {
            return None;
        }
        if trimmed.starts_with('#')
            || trimmed.starts_with('/')
            || trimmed.starts_with("./")
            || trimmed.starts_with("../")
        {
            return Some(trimmed);
        }
        if let Some((scheme, _)) = trimmed.split_once(':')
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            let lower = scheme.to_ascii_lowercase();
            return matches!(lower.as_str(), "https" | "http" | "mailto").then_some(trimmed);
        }
        Some(trimmed)
    }

    pub fn sanitize_image(self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        if trimmed.is_empty()
            || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
            || trimmed.starts_with("//")
        {
            return None;
        }
        if trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../") {
            return Some(trimmed);
        }
        if let Some((scheme, _)) = trimmed.split_once(':')
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            let lower = scheme.to_ascii_lowercase();
            return matches!(lower.as_str(), "https" | "http").then_some(trimmed);
        }
        Some(trimmed)
    }

    #[cfg(feature = "html")]
    pub(crate) fn filter_event(event: Event<'a>) -> Option<Event<'a>> {
        match event {
            Event::Html(_) | Event::InlineHtml(_) => None,
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = match Self(&dest_url).sanitize_link() {
                    Some(_) => dest_url,
                    None => CowStr::Borrowed(""),
                };
                Some(Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }))
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = match Self(&dest_url).sanitize_image() {
                    Some(_) => dest_url,
                    None => CowStr::Borrowed(""),
                };
                Some(Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }))
            }
            other => Some(other),
        }
    }
}
