#[cfg(feature = "html")]
use pulldown_cmark::{CowStr, Event, Tag};

pub struct MarkdownUrl<'a>(pub &'a str);

impl<'a> MarkdownUrl<'a> {
    fn has_protocol_relative_prefix(trimmed: &str) -> bool {
        matches!(trimmed.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..])
    }

    pub fn sanitize_link(self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        if trimmed.is_empty() {
            return Some(trimmed);
        }
        if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
            || Self::has_protocol_relative_prefix(trimmed)
        {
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
            || Self::has_protocol_relative_prefix(trimmed)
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
    pub(crate) fn filter_event<'e>(event: Event<'e>) -> Option<Event<'e>> {
        match event {
            Event::Html(_) | Event::InlineHtml(_) => None,
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = match MarkdownUrl(&dest_url).sanitize_link() {
                    Some(sanitized) if sanitized.len() == dest_url.len() => dest_url,
                    Some(sanitized) => CowStr::Boxed(sanitized.to_string().into_boxed_str()),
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
                let dest_url = match MarkdownUrl(&dest_url).sanitize_image() {
                    Some(sanitized) if sanitized.len() == dest_url.len() => dest_url,
                    Some(sanitized) => CowStr::Boxed(sanitized.to_string().into_boxed_str()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_backslash_protocol_relative_bypasses() {
        for raw in [
            "//evil.com/a",
            "/\\evil.com/a",
            "\\/evil.com/a",
            "\\\\evil.com/a",
            "  /\\evil.com/a  ",
        ] {
            assert_eq!(MarkdownUrl(raw).sanitize_link(), None, "{raw}");
            assert_eq!(MarkdownUrl(raw).sanitize_image(), None, "{raw}");
        }
        assert_eq!(
            MarkdownUrl("/docs/guide").sanitize_link(),
            Some("/docs/guide")
        );
        assert_eq!(
            MarkdownUrl(" https://vmux.ai ").sanitize_link(),
            Some("https://vmux.ai")
        );
    }
}
