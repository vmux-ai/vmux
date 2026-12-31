#[cfg(feature = "html")]
use pulldown_cmark::{CowStr, Event, Tag};

pub struct Url<'a>(pub &'a str);

impl<'a> TryFrom<Url<'a>> for &'a str {
    type Error = ();

    fn try_from(url: Url<'a>) -> Result<Self, Self::Error> {
        let trimmed = url.0.trim();
        if trimmed.is_empty() {
            return Ok(trimmed);
        }
        if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
            || matches!(trimmed.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..])
        {
            return Err(());
        }
        if trimmed.starts_with('#')
            || trimmed.starts_with('/')
            || trimmed.starts_with("./")
            || trimmed.starts_with("../")
        {
            return Ok(trimmed);
        }
        if let Some((scheme, _)) = trimmed.split_once(':')
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            let lower = scheme.to_ascii_lowercase();
            return matches!(lower.as_str(), "https" | "http" | "mailto")
                .then_some(trimmed)
                .ok_or(());
        }
        Ok(trimmed)
    }
}

#[cfg(feature = "html")]
pub(crate) struct FilteredEvent<'e>(pub(crate) Event<'e>);

#[cfg(feature = "html")]
impl<'e> From<FilteredEvent<'e>> for Option<Event<'e>> {
    fn from(input: FilteredEvent<'e>) -> Self {
        match input.0 {
            Event::Html(_) | Event::InlineHtml(_) => None,
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = match <&str>::try_from(Url(&dest_url)) {
                    Ok(sanitized) if sanitized.len() == dest_url.len() => dest_url,
                    Ok(sanitized) => CowStr::Boxed(sanitized.to_string().into_boxed_str()),
                    Err(()) => CowStr::Borrowed(""),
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
                let sanitized_image = <&str>::try_from(Url(&dest_url)).ok().filter(|safe| {
                    !safe.is_empty()
                        && !safe
                            .split_once(':')
                            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("mailto"))
                });
                let dest_url = match sanitized_image {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RichLinkLabel<'a> {
    pub url: &'a str,
    pub app_scheme: &'a str,
}

impl<'a> TryFrom<RichLinkLabel<'a>> for &'a str {
    type Error = ();

    fn try_from(label: RichLinkLabel<'a>) -> Result<Self, Self::Error> {
        let trimmed = label.url.trim();
        let rest = trimmed
            .split_at_checked(8)
            .filter(|(p, _)| p.eq_ignore_ascii_case("https://"))
            .map(|(_, r)| r)
            .or_else(|| {
                trimmed
                    .split_at_checked(7)
                    .filter(|(p, _)| p.eq_ignore_ascii_case("http://"))
                    .map(|(_, r)| r)
            })
            .ok_or(())?;
        let authority = rest.split(['/', '?', '#', '\\']).next().ok_or(())?;
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host_port
            .strip_prefix('[')
            .and_then(|r| r.split_once(']').map(|(ip, _)| ip))
            .unwrap_or_else(|| host_port.split_once(':').map_or(host_port, |(h, _)| h));
        let valid = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'));
        valid.then_some(host).ok_or(())
    }
}

impl TryFrom<RichLinkLabel<'_>> for String {
    type Error = ();

    fn try_from(label: RichLinkLabel<'_>) -> Result<Self, Self::Error> {
        let trimmed = label.url.trim();
        if let Ok(rest) = <&str>::try_from(AppSchemeRest {
            url: trimmed,
            scheme: label.app_scheme,
        }) {
            let clean = rest
                .split(['?', '#'])
                .next()
                .unwrap_or(rest)
                .trim_end_matches('/');
            return (!clean.is_empty()).then(|| clean.to_string()).ok_or(());
        }
        let host = <&str>::try_from(label)?;
        let short_host = host.strip_prefix("www.").unwrap_or(host);
        let after_scheme = trimmed.split_once("://").ok_or(())?.1;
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
                return Ok(format!("{repo}#{number}"));
            }
            if let [owner, repo, ..] = segments.as_slice() {
                return Ok(format!("{owner}/{repo}"));
            }
        }
        if short_host.eq_ignore_ascii_case("linear.app")
            && let [_, "issue", id, ..] = segments.as_slice()
        {
            return Ok((*id).to_string());
        }
        if path.is_empty() {
            return Ok(short_host.to_string());
        }
        let combined = format!("{short_host}/{path}");
        if combined.chars().count() <= 36 {
            Ok(combined)
        } else {
            let truncated: Self = combined.chars().take(35).collect();
            Ok(format!("{truncated}\u{2026}"))
        }
    }
}

#[cfg(any(feature = "html", test))]
pub(crate) struct ExternalHost<'a> {
    pub(crate) url: &'a str,
    pub(crate) app_scheme: &'a str,
}

#[cfg(any(feature = "html", test))]
impl TryFrom<ExternalHost<'_>> for String {
    type Error = ();

    fn try_from(target: ExternalHost<'_>) -> Result<Self, Self::Error> {
        let trimmed = target.url.trim();
        let scheme = target.app_scheme.trim().to_ascii_lowercase();
        if let Ok(rest) = <&str>::try_from(AppSchemeRest {
            url: trimmed,
            scheme: &scheme,
        }) {
            let host = rest
                .split(['/', '?', '#'])
                .next()
                .filter(|h| {
                    !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                .ok_or(())?;
            let lower = host.to_ascii_lowercase();
            return Ok(format!("{scheme}://{lower}/assets/favicons/{lower}.svg"));
        }
        let host = <&str>::try_from(RichLinkLabel {
            url: trimmed,
            app_scheme: target.app_scheme,
        })?;
        let valid = !scheme.is_empty()
            && host.contains('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'));
        valid
            .then(|| format!("{scheme}://favicon/host/{}.png", host.to_ascii_lowercase()))
            .ok_or(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextUrlParts<'a> {
    pub text: &'a str,
    pub app_scheme: &'a str,
}

impl<'a> From<TextUrlParts<'a>> for Vec<(bool, &'a str)> {
    fn from(input: TextUrlParts<'a>) -> Self {
        let mut out = Self::new();
        let mut cursor = 0;
        let bytes = input.text;
        let app_scheme = input.app_scheme;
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
            if String::try_from(RichLinkLabel {
                url: url_slice,
                app_scheme,
            })
            .is_ok()
            {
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
            assert_eq!(<&str>::try_from(Url(raw)), Err(()), "{raw}");
        }
        assert_eq!(<&str>::try_from(Url("/docs/guide")), Ok("/docs/guide"));
        assert_eq!(
            <&str>::try_from(Url(" https://vmux.ai ")),
            Ok("https://vmux.ai")
        );
    }

    #[test]
    fn rich_link_and_text_parts_use_configured_app_scheme() {
        assert_eq!(
            String::try_from(RichLinkLabel {
                url: "app://settings/profile",
                app_scheme: "app",
            })
            .ok()
            .as_deref(),
            Some("settings/profile")
        );
        assert_eq!(
            String::try_from(ExternalHost {
                url: "app://settings/profile",
                app_scheme: "app",
            })
            .ok()
            .as_deref(),
            Some("app://settings/assets/favicons/settings.svg")
        );
        assert_eq!(
            String::try_from(ExternalHost {
                url: "https://github.com/vmux-ai/vmux",
                app_scheme: "app",
            })
            .ok()
            .as_deref(),
            Some("app://favicon/host/github.com.png")
        );
        assert_eq!(
            String::try_from(ExternalHost {
                url: "https://github.com/vmux-ai/vmux",
                app_scheme: "",
            })
            .ok(),
            None
        );
        assert_eq!(
            Vec::from(TextUrlParts {
                text: "open app://tools/lsp and https://example.com.",
                app_scheme: "app",
            }),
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
