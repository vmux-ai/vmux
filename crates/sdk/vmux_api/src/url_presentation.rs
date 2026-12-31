use std::ops::Range;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

pub struct UrlPresentation<'a> {
    canonical: &'a str,
    text: String,
    url: Option<url::Url>,
    segments: Vec<Segment>,
}

struct Segment {
    start: usize,
    end: usize,
    value: String,
    embedded_file: bool,
}

impl<'a> From<&'a str> for UrlPresentation<'a> {
    fn from(canonical: &'a str) -> Self {
        let mut presentation = Self {
            canonical,
            text: canonical.to_string(),
            url: None,
            segments: Vec::new(),
        };
        let Ok(url) = url::Url::parse(canonical) else {
            return presentation;
        };
        if url.as_str() != canonical
            || !matches!(url.scheme(), "vmux" | "file" | "git" | "http" | "https")
            || url.cannot_be_a_base()
        {
            return presentation;
        }
        let Some(parts) = url.path_segments() else {
            return presentation;
        };
        let mut text = url[..url::Position::BeforePath].to_string();
        if url.path().starts_with('/') {
            text.push('/');
        }
        for (index, part) in parts.enumerate() {
            if index > 0 {
                text.push('/');
            }
            let value = percent_encoding::percent_decode_str(part)
                .decode_utf8()
                .map(|value| value.into_owned())
                .unwrap_or_else(|_| part.to_string());
            let file = url::Url::parse(&value)
                .ok()
                .filter(|url| url.scheme() == "file")
                .and_then(|url| Option::<String>::from(DecodedFilePath(&url)));
            let mut decoded = file
                .as_ref()
                .map(|path| format!("file://{path}"))
                .unwrap_or_else(|| value.clone());
            let mut embedded_file = file.is_some();
            if decoded.chars().any(char::is_control) {
                decoded = part.to_string();
                embedded_file = false;
            }
            let start = text.len();
            text.push_str(&decoded);
            presentation.segments.push(Segment {
                start,
                end: text.len(),
                value,
                embedded_file,
            });
        }
        text.push_str(&url[url::Position::AfterPath..]);
        presentation.text = text;
        presentation.url = Some(url);
        presentation
    }
}

impl AsRef<str> for UrlPresentation<'_> {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

struct DecodedFilePath<'a>(&'a url::Url);

impl From<DecodedFilePath<'_>> for Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    fn from(input: DecodedFilePath<'_>) -> Self {
        input
            .0
            .to_file_path()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }

    #[cfg(target_arch = "wasm32")]
    fn from(input: DecodedFilePath<'_>) -> Self {
        percent_encoding::percent_decode_str(input.0.path())
            .decode_utf8()
            .ok()
            .map(|path| path.into_owned())
    }
}

#[derive(Clone, Copy)]
pub struct UrlPresentationEdit<'a> {
    pub presentation: &'a UrlPresentation<'a>,
    pub edited: &'a str,
}

impl From<UrlPresentationEdit<'_>> for String {
    fn from(input: UrlPresentationEdit<'_>) -> Self {
        let UrlPresentationEdit {
            presentation,
            edited,
        } = input;
        if edited == presentation.text || edited == presentation.canonical {
            return presentation.canonical.to_string();
        }
        if presentation.text == presentation.canonical {
            return edited.to_string();
        }
        let Some(url) = presentation.url.clone() else {
            return edited.to_string();
        };
        let prefix = presentation
            .text
            .chars()
            .zip(edited.chars())
            .take_while(|(left, right)| left == right)
            .map(|(character, _)| character.len_utf8())
            .sum::<usize>();
        let suffix = presentation
            .text
            .get(prefix..)
            .unwrap_or_default()
            .chars()
            .rev()
            .zip(edited.get(prefix..).unwrap_or_default().chars().rev())
            .take_while(|(left, right)| left == right)
            .map(|(character, _)| character.len_utf8())
            .sum::<usize>();
        let old_end = presentation.text.len() - suffix;
        let new_end = edited.len() - suffix;
        let inserted = edited.get(prefix..new_end).unwrap_or_default();
        if inserted.contains('%')
            && let Ok(pasted) = url::Url::parse(edited)
            && pasted.as_str() == edited
            && pasted
                .path_segments()
                .is_some_and(|parts| parts.count() == presentation.segments.len())
        {
            return edited.to_string();
        }
        let authority_end = presentation
            .segments
            .first()
            .map(|segment| segment.start.saturating_sub(1))
            .unwrap_or(presentation.text.len());
        let path_end = presentation
            .segments
            .last()
            .map(|segment| segment.end)
            .unwrap_or(authority_end);
        if prefix >= path_end && (old_end > path_end || inserted.starts_with(['?', '#'])) {
            return Self::from(SuffixReplacement {
                current: presentation.text.get(path_end..).unwrap_or_default(),
                range: prefix - path_end..old_end - path_end,
                inserted,
                url: &url,
                edited,
            });
        }
        let Some(index) = presentation
            .segments
            .iter()
            .position(|segment| segment.start <= prefix && old_end <= segment.end)
        else {
            if old_end <= authority_end {
                return Self::from(AuthorityReplacement {
                    current: presentation.text.get(..authority_end).unwrap_or_default(),
                    range: prefix..old_end,
                    inserted,
                    url: &url,
                    edited,
                });
            }
            return edited.to_string();
        };
        let segment = &presentation.segments[index];
        let mut changed = presentation
            .text
            .get(segment.start..segment.end)
            .unwrap_or_default()
            .to_string();
        changed.replace_range(prefix - segment.start..old_end - segment.start, inserted);
        Self::from(SegmentEdit {
            segments: &presentation.segments,
            index,
            changed: &changed,
            segment,
            inserted,
            url,
            edited,
        })
    }
}

struct AuthorityReplacement<'a> {
    current: &'a str,
    range: Range<usize>,
    inserted: &'a str,
    url: &'a url::Url,
    edited: &'a str,
}

impl From<AuthorityReplacement<'_>> for String {
    fn from(input: AuthorityReplacement<'_>) -> Self {
        let mut authority = input.current.to_string();
        authority.replace_range(input.range, input.inserted);
        url::Url::parse(&format!(
            "{authority}{}",
            &input.url[url::Position::BeforePath..]
        ))
        .map(|url| url.to_string())
        .unwrap_or_else(|_| input.edited.to_string())
    }
}

struct SuffixReplacement<'a> {
    current: &'a str,
    range: Range<usize>,
    inserted: &'a str,
    url: &'a url::Url,
    edited: &'a str,
}

impl From<SuffixReplacement<'_>> for String {
    fn from(input: SuffixReplacement<'_>) -> Self {
        let mut suffix = input.current.to_string();
        suffix.replace_range(input.range, input.inserted);
        url::Url::parse(&format!(
            "{}{suffix}",
            &input.url[..url::Position::AfterPath]
        ))
        .map(|url| url.to_string())
        .unwrap_or_else(|_| input.edited.to_string())
    }
}

struct SegmentEdit<'a> {
    segments: &'a [Segment],
    index: usize,
    changed: &'a str,
    segment: &'a Segment,
    inserted: &'a str,
    url: url::Url,
    edited: &'a str,
}

impl From<SegmentEdit<'_>> for String {
    fn from(input: SegmentEdit<'_>) -> Self {
        let SegmentEdit {
            segments,
            index,
            changed,
            segment,
            inserted,
            mut url,
            edited,
        } = input;
        if !segment.embedded_file
            && !segment.value.contains('/')
            && inserted.contains(['/', '?', '#'])
        {
            return Self::from(SegmentDelimiterEdit {
                segments,
                index,
                changed,
                url,
                edited,
            });
        }
        let value = if segment.embedded_file {
            let Some(path) = changed.strip_prefix("file://") else {
                return edited.to_string();
            };
            let Ok(EmbeddedFileUrl(url)) = EmbeddedFileUrl::try_from(path) else {
                return edited.to_string();
            };
            url.to_string()
        } else {
            changed.to_string()
        };
        let mut parts = segments
            .iter()
            .map(|segment| segment.value.clone())
            .collect::<Vec<_>>();
        parts[index] = value;
        if let Ok(mut target) = url.path_segments_mut() {
            target.clear().extend(parts);
        }
        url.to_string()
    }
}

struct SegmentDelimiterEdit<'a> {
    segments: &'a [Segment],
    index: usize,
    changed: &'a str,
    url: url::Url,
    edited: &'a str,
}

impl From<SegmentDelimiterEdit<'_>> for String {
    fn from(input: SegmentDelimiterEdit<'_>) -> Self {
        let SegmentDelimiterEdit {
            segments,
            index,
            changed,
            mut url,
            edited,
        } = input;
        let suffix_at = changed.find(['?', '#']).unwrap_or(changed.len());
        let (path_part, extra_suffix) = changed.split_at(suffix_at);
        let mut parts = segments
            .iter()
            .map(|segment| segment.value.clone())
            .collect::<Vec<_>>();
        let replacement: Vec<Self> = path_part.split('/').map(str::to_string).collect();
        if extra_suffix.is_empty() {
            parts.splice(index..=index, replacement);
            if let Ok(mut target) = url.path_segments_mut() {
                target.clear().extend(parts);
            }
            return url.to_string();
        }
        let trailing_path = segments[index + 1..]
            .iter()
            .fold(Self::new(), |mut acc, segment| {
                acc.push('/');
                acc.push_str(&segment.value);
                acc
            });
        parts.splice(index.., replacement);
        if let Ok(mut target) = url.path_segments_mut() {
            target.clear().extend(parts);
        }
        let existing_suffix = &url[url::Position::AfterPath..];
        url::Url::parse(&format!(
            "{}{extra_suffix}{trailing_path}{existing_suffix}",
            &url[..url::Position::AfterPath]
        ))
        .map(|url| url.to_string())
        .unwrap_or_else(|_| edited.to_string())
    }
}

struct EmbeddedFileUrl(url::Url);

impl TryFrom<&str> for EmbeddedFileUrl {
    type Error = ();

    #[cfg(not(target_arch = "wasm32"))]
    fn try_from(path: &str) -> Result<Self, Self::Error> {
        url::Url::from_file_path(Path::new(path)).map(Self)
    }

    #[cfg(target_arch = "wasm32")]
    fn try_from(path: &str) -> Result<Self, Self::Error> {
        let mut url = url::Url::parse("file:///").map_err(|_| ())?;
        let segments = path.trim_start_matches('/').split('/');
        url.path_segments_mut()?.clear().extend(segments);
        Ok(Self(url))
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    #[test]
    fn inserting_query_or_fragment_into_middle_segment_preserves_trailing_segments() {
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &UrlPresentation::from("https://example.com/a%20b/c/d"),
                edited: "https://example.com/a b/c?q=1/d",
            }),
            "https://example.com/a%20b/c?q=1/d"
        );
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &UrlPresentation::from("https://example.com/a%20b/c/d?x=1"),
                edited: "https://example.com/a b/c#frag/d?x=1",
            }),
            "https://example.com/a%20b/c#frag/d?x=1"
        );
    }

    #[test]
    fn incremental_url_entry_and_deletion_preserve_the_draft() {
        for target in [
            "https://accounts.google.com",
            "http://localhost:3000/path?query=value#section",
            "https://EXAMPLE.com:443/path",
            "file:///tmp/a project/日本語",
            "vmux://tools/acp",
        ] {
            let mut draft = String::new();
            for character in target.chars() {
                let edited = format!("{draft}{character}");
                draft = String::from(UrlPresentationEdit {
                    presentation: &UrlPresentation::from(draft.as_str()),
                    edited: edited.as_str(),
                });
                assert_eq!(draft, edited);
                assert_eq!(UrlPresentation::from(draft.as_str()).as_ref(), edited);
            }
            while !draft.is_empty() {
                let mut edited = draft.clone();
                edited.pop();
                draft = String::from(UrlPresentationEdit {
                    presentation: &UrlPresentation::from(draft.as_str()),
                    edited: edited.as_str(),
                });
                assert_eq!(draft, edited);
                assert_eq!(UrlPresentation::from(draft.as_str()).as_ref(), edited);
            }
        }
    }

    #[test]
    fn plain_url_edits_preserve_path_delimiters_and_authority_spelling() {
        for (original, edited) in [
            ("https://example.com/", "https://example.com"),
            ("https://example.com/path", "https://example.com/path/child"),
            ("https://example.com/path", "https://EXAMPLE.com:443/path"),
        ] {
            assert_eq!(
                String::from(UrlPresentationEdit {
                    presentation: &UrlPresentation::from(original),
                    edited,
                }),
                edited
            );
        }
    }

    #[test]
    fn embedded_file_paths_and_branches_display_readably_and_round_trip_after_edits() {
        let base = env::temp_dir();
        let path = base.join("a project").join("日本語%2F");
        let file = url::Url::from_file_path(&path).unwrap();
        let mut canonical = url::Url::parse("vmux://git/").unwrap();
        canonical.path_segments_mut().unwrap().clear().extend([
            "branch-changes",
            file.as_str(),
            "feature/topic",
        ]);
        let presentation = UrlPresentation::from(canonical.as_str());
        assert_eq!(
            presentation.as_ref(),
            format!(
                "vmux://git/branch-changes/file://{}/feature/topic",
                path.display()
            )
        );
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &presentation,
                edited: presentation.as_ref(),
            }),
            canonical.as_str()
        );
        let edited_text = presentation
            .as_ref()
            .replace("feature/topic", "feature/new");
        let edited = String::from(UrlPresentationEdit {
            presentation: &presentation,
            edited: &edited_text,
        });
        let parsed = url::Url::parse(&edited).unwrap();
        let parts = parsed.path_segments().unwrap().collect::<Vec<_>>();
        assert_eq!(
            percent_encoding::percent_decode_str(parts[1])
                .decode_utf8()
                .unwrap(),
            file.as_str()
        );
        assert_eq!(
            percent_encoding::percent_decode_str(parts[2])
                .decode_utf8()
                .unwrap(),
            "feature/new"
        );
        let moved_text = presentation
            .as_ref()
            .replace("a project", "another project");
        let moved = String::from(UrlPresentationEdit {
            presentation: &presentation,
            edited: &moved_text,
        });
        let parsed = url::Url::parse(&moved).unwrap();
        let file =
            percent_encoding::percent_decode_str(parsed.path_segments().unwrap().nth(1).unwrap())
                .decode_utf8()
                .unwrap();
        assert_eq!(
            url::Url::parse(&file).unwrap().to_file_path().unwrap(),
            base.join("another project").join("日本語%2F")
        );
    }

    #[test]
    fn plain_queries_and_canonical_pastes_preserve_their_meaning() {
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &UrlPresentation::from("find %20 notes"),
                edited: "find %20 other notes",
            }),
            "find %20 other notes"
        );
        let presentation = UrlPresentation::from("https://example.com/a%20b");
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &presentation,
                edited: "https://other.com/a%20b",
            }),
            "https://other.com/a%20b"
        );
        assert_eq!(
            UrlPresentation::from("https://example.com/%0A").as_ref(),
            "https://example.com/%0A"
        );
        let presentation = UrlPresentation::from("file:///tmp/a%20b/%252F");
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &presentation,
                edited: "file:///tmp/ab/%2F",
            }),
            "file:///tmp/ab/%252F"
        );
        assert_eq!(
            String::from(UrlPresentationEdit {
                presentation: &presentation,
                edited: "file:///tmp/a%20c/%252F",
            }),
            "file:///tmp/a%20c/%252F"
        );
    }
}
