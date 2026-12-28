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

struct AppSchemeRest<'a> {
    url: &'a str,
    scheme: &'a str,
}

impl<'a> TryFrom<AppSchemeRest<'a>> for &'a str {
    type Error = ();

    fn try_from(value: AppSchemeRest<'a>) -> Result<Self, Self::Error> {
        let scheme = value.scheme.trim();
        if scheme.is_empty() {
            return Err(());
        }
        let (candidate, rest) = value.url.split_once("://").ok_or(())?;
        candidate
            .eq_ignore_ascii_case(scheme)
            .then_some(rest)
            .ok_or(())
    }
}

pub struct RichLinkLabel<'a>(pub &'a str);

impl<'a> RichLinkLabel<'a> {
    pub fn host(self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        let rest = trimmed
            .split_at_checked(8)
            .filter(|(p, _)| p.eq_ignore_ascii_case("https://"))
            .map(|(_, r)| r)
            .or_else(|| {
                trimmed
                    .split_at_checked(7)
                    .filter(|(p, _)| p.eq_ignore_ascii_case("http://"))
                    .map(|(_, r)| r)
            })?;
        let authority = rest.split(['/', '?', '#', '\\']).next()?;
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host_port
            .strip_prefix('[')
            .and_then(|r| r.split_once(']').map(|(ip, _)| ip))
            .unwrap_or_else(|| host_port.split_once(':').map_or(host_port, |(h, _)| h));
        let valid = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'));
        valid.then_some(host)
    }

    pub fn favicon_url(self, app_scheme: &str) -> Option<String> {
        let trimmed = self.0.trim();
        let scheme = app_scheme.trim().to_ascii_lowercase();
        if let Ok(rest) = <&str>::try_from(AppSchemeRest {
            url: trimmed,
            scheme: &scheme,
        }) {
            let host = rest.split(['/', '?', '#']).next().filter(|h| {
                !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })?;
            let lower = host.to_ascii_lowercase();
            return Some(format!("{scheme}://{lower}/assets/favicons/{lower}.svg"));
        }
        ExternalHost(self.host()?).favicon_url(&scheme)
    }

    pub fn compact_title(self, app_scheme: &str) -> Option<String> {
        let trimmed = self.0.trim();
        if let Ok(rest) = <&str>::try_from(AppSchemeRest {
            url: trimmed,
            scheme: app_scheme,
        }) {
            let clean = rest
                .split(['?', '#'])
                .next()
                .unwrap_or(rest)
                .trim_end_matches('/');
            return (!clean.is_empty()).then(|| clean.to_string());
        }
        let host = self.host()?;
        let short_host = host.strip_prefix("www.").unwrap_or(host);
        let after_scheme = trimmed.split_once("://")?.1;
        let path = after_scheme
            .split_once('/')
            .map(|(_, p)| p)
            .unwrap_or("")
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_matches('/');
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if short_host.eq_ignore_ascii_case("github.com") {
            if let [_, repo, kind, number, ..] = segments.as_slice()
                && matches!(*kind, "pull" | "issues")
                && number.bytes().all(|b| b.is_ascii_digit())
            {
                return Some(format!("{repo}#{number}"));
            }
            if let [owner, repo, ..] = segments.as_slice() {
                return Some(format!("{owner}/{repo}"));
            }
        }
        if short_host.eq_ignore_ascii_case("linear.app")
            && let [_, "issue", id, ..] = segments.as_slice()
        {
            return Some((*id).to_string());
        }
        if path.is_empty() {
            return Some(short_host.to_string());
        }
        let combined = format!("{short_host}/{path}");
        if combined.chars().count() <= 36 {
            Some(combined)
        } else {
            let truncated: String = combined.chars().take(35).collect();
            Some(format!("{truncated}\u{2026}"))
        }
    }
}

struct ExternalHost<'a>(&'a str);

impl ExternalHost<'_> {
    fn favicon_url(self, app_scheme: &str) -> Option<String> {
        let scheme = app_scheme.trim().to_ascii_lowercase();
        let valid = !scheme.is_empty()
            && self.0.contains('.')
            && self
                .0
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'));
        valid.then(|| {
            format!(
                "{scheme}://favicon/host/{}.png",
                self.0.to_ascii_lowercase()
            )
        })
    }
}

pub struct TextUrlParts<'a>(pub &'a str);

impl<'a> TextUrlParts<'a> {
    pub fn split(self, app_scheme: &str) -> Vec<(bool, &'a str)> {
        let mut out = Vec::new();
        let mut cursor = 0;
        let bytes = self.0;
        let custom_prefix = (!app_scheme.trim().is_empty())
            .then(|| format!("{}://", app_scheme.trim().to_ascii_lowercase()));
        while let Some(rest) = bytes.get(cursor..) {
            let next = ["https://", "http://"]
                .into_iter()
                .chain(custom_prefix.as_deref())
                .filter_map(|scheme| rest.find(scheme).map(|pos| cursor + pos))
                .min();
            let Some(start) = next else {
                if !rest.is_empty() {
                    out.push((false, rest));
                }
                break;
            };
            if start > cursor
                && let Some(plain) = bytes.get(cursor..start)
            {
                out.push((false, plain));
            }
            let tail = bytes.get(start..).unwrap_or_default();
            let raw_len = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
                .unwrap_or(tail.len());
            let mut url_slice = tail.get(..raw_len).unwrap_or_default();
            while let Some(last) = url_slice.chars().next_back() {
                if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}') {
                    let next_len = url_slice.len().saturating_sub(last.len_utf8());
                    url_slice = url_slice.get(..next_len).unwrap_or_default();
                } else {
                    break;
                }
            }
            if RichLinkLabel(url_slice).compact_title(app_scheme).is_some() {
                out.push((true, url_slice));
                cursor = start + url_slice.len();
            } else {
                let step = start + raw_len.max(1);
                if let Some(plain) = bytes.get(start..step) {
                    out.push((false, plain));
                }
                cursor = step;
            }
        }
        out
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

    #[test]
    fn rich_link_and_text_parts_use_configured_app_scheme() {
        assert_eq!(
            RichLinkLabel("app://settings/profile")
                .compact_title("app")
                .as_deref(),
            Some("settings/profile")
        );
        assert_eq!(
            RichLinkLabel("app://settings/profile")
                .favicon_url("app")
                .as_deref(),
            Some("app://settings/assets/favicons/settings.svg")
        );
        assert_eq!(
            RichLinkLabel("https://github.com/vmux-ai/vmux")
                .favicon_url("app")
                .as_deref(),
            Some("app://favicon/host/github.com.png")
        );
        assert_eq!(
            RichLinkLabel("https://github.com/vmux-ai/vmux").favicon_url(""),
            None
        );
        assert_eq!(
            TextUrlParts("open app://tools/lsp and https://example.com.").split("app"),
            vec![
                (false, "open "),
                (true, "app://tools/lsp"),
                (false, " and "),
                (true, "https://example.com"),
                (false, "."),
            ]
        );
    }
}
