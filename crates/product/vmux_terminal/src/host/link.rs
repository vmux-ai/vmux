use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use unicode_width::UnicodeWidthChar;
use vmux_contract::OpenRequest;
use vmux_contract::event::{LinkRange, TermLine};
use vmux_ecs::{JobWake, UiEvent, UiIpcEventPlugin};
use vmux_path::{NavigationAnalysis, NavigationText};

use crate::event::TermLinkOpenRequest;

pub(super) struct LinkPlugin;

impl Plugin for LinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(TermLinkOpenRequest,)>::default())
            .add_observer(term_open);
    }
}

fn term_open(
    trigger: On<UiEvent<TermLinkOpenRequest>>,
    mut stack_requests: MessageWriter<OpenRequest>,
    wake: Option<Res<JobWake>>,
) {
    let url = trigger.payload.url.clone();
    if url.is_empty() || !AllowedUrl::from(url.as_str()).0 {
        return;
    }
    stack_requests.write(OpenRequest {
        url: Some(url),
        policy: vmux_contract::OpenPolicy::ReplaceStartup,
    });
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

pub(super) struct LinkAnnotations;

impl LinkAnnotations {
    const TRAILING_TRIM: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'', '>'];
    const LEADING_TRIM: &[char] = &['(', '[', '{', '<', '"', '\''];
    const MAX_LINKS_PER_LINE: usize = 16;
}

impl From<(Option<&Path>, &mut TermLine)> for LinkAnnotations {
    fn from((cwd, line): (Option<&Path>, &mut TermLine)) -> Self {
        line.links
            .retain(|link| AllowedUrl::from(link.url.as_str()).0);
        let osc8_links = line.links.clone();

        let mut text = String::with_capacity(line.spans.iter().map(|span| span.text.len()).sum());
        for span in &line.spans {
            text.push_str(&span.text);
        }
        let may_hold = text.contains('/')
            || text
                .as_bytes()
                .windows(5)
                .any(|window| window.eq_ignore_ascii_case(b"data:"));
        if text.is_empty() || !may_hold {
            return Self;
        }

        let chars: Vec<char> = text.chars().collect();
        let mut detected = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            if chars[i].is_whitespace() {
                i += 1;
                continue;
            }
            let mut start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            let mut end = i;
            while start < end && Self::LEADING_TRIM.contains(&chars[start]) {
                start += 1;
            }
            while end > start && Self::TRAILING_TRIM.contains(&chars[end - 1]) {
                end -= 1;
            }
            if end <= start {
                continue;
            }
            let token: String = chars[start..end].iter().collect();
            if let Some(url) = ResolvedLink::from((cwd, token.as_str())).0 {
                detected.push((start, end, url));
            }
        }
        if detected.is_empty() {
            return Self;
        }

        let mut cols: Vec<(u16, u16)> = Vec::with_capacity(chars.len());
        for span in &line.spans {
            let (mut col, mut prev) = (span.col, (span.col, 1u16));
            for ch in span.text.chars() {
                let w = UnicodeWidthChar::width(ch).unwrap_or(0) as u16;
                let cell = if w == 0 { prev } else { (col, w) };
                cols.push(cell);
                if w > 0 {
                    prev = cell;
                    col = col.saturating_add(w);
                }
            }
        }
        let remaining = Self::MAX_LINKS_PER_LINE.saturating_sub(line.links.len());
        for (start, end, url) in detected.into_iter().take(remaining) {
            if let (Some(&(start_col, _)), Some(&(last_col, last_w))) =
                (cols.get(start), cols.get(end - 1))
            {
                let end_col = last_col.saturating_add(last_w.max(1)).saturating_sub(1);
                let overlaps = osc8_links
                    .iter()
                    .any(|existing| start_col <= existing.end_col && end_col >= existing.start_col);
                if !overlaps {
                    line.links.push(LinkRange {
                        start_col,
                        end_col,
                        url,
                    });
                }
            }
        }
        Self
    }
}

struct AllowedUrl(bool);

impl From<&str> for AllowedUrl {
    fn from(token: &str) -> Self {
        if NavigationAnalysis::from(NavigationText(token)).is_data_uri {
            return Self(true);
        }
        if token
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
        {
            return Self(true);
        }
        let Some((scheme, _)) = token.split_once("://") else {
            return Self(false);
        };
        Self(
            scheme.eq_ignore_ascii_case("http")
                || scheme.eq_ignore_ascii_case("https")
                || scheme.eq_ignore_ascii_case("file")
                || scheme.eq_ignore_ascii_case("vmux"),
        )
    }
}

struct ResolvedLink(Option<String>);

impl From<(Option<&Path>, &str)> for ResolvedLink {
    fn from((cwd, token): (Option<&Path>, &str)) -> Self {
        let query = NavigationAnalysis::from(NavigationText(token));
        if AllowedUrl::from(token).0 {
            return Self(Some(token.to_string()));
        }
        if token.contains("://") {
            return Self(None);
        }
        let has_name = !token.contains('\\')
            && token
                .chars()
                .any(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'));
        if !query.looks_like_path || !has_name {
            return Self(None);
        }
        let expanded = if let Some(rest) = token.strip_prefix("~/") {
            let Some(home) = vmux_path::UserHome::try_from(()).ok() else {
                return Self(None);
            };
            home.join(rest)
        } else {
            let path = Path::new(token);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                let Some(cwd) = cwd else {
                    return Self(None);
                };
                cwd.join(path)
            }
        };
        Self(
            url::Url::from_file_path(&expanded)
                .ok()
                .map(String::from)
                .or_else(|| Some(format!("file://{}", expanded.to_string_lossy()))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_contract::event::TermSpan;
    use vmux_contract::team::User;

    #[test]
    fn link_open_emits_stack_open_request() {
        #[derive(Resource, Default)]
        struct Captured(Vec<OpenRequest>);

        fn capture(mut requests: MessageReader<OpenRequest>, mut captured: ResMut<Captured>) {
            for request in requests.read() {
                captured.0.push(request.clone());
            }
        }

        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<OpenRequest>()
            .init_resource::<Captured>()
            .add_observer(term_open)
            .add_systems(Update, capture);
        let webview = app.world_mut().spawn(User).id();

        app.world_mut().trigger(UiEvent::<TermLinkOpenRequest> {
            page: webview,
            payload: TermLinkOpenRequest {
                url: "https://vmux.ai".into(),
            },
        });
        app.update();

        let captured = app.world().resource::<Captured>();
        assert!(captured.0.iter().any(|request| matches!(
            request,
            OpenRequest {
                url: Some(url),
                policy: vmux_contract::OpenPolicy::ReplaceStartup,
            } if url == "https://vmux.ai"
        )));
    }

    fn line_of(text: &str) -> TermLine {
        TermLine {
            spans: vec![TermSpan {
                text: text.to_string(),
                col: 0,
                grid_cols: text.chars().count() as u16,
                ..Default::default()
            }],
            links: Vec::new(),
        }
    }

    #[test]
    fn detects_https_url() {
        let mut l = line_of("see https://vmux.ai/docs now");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 1);
        assert_eq!(l.links[0].url, "https://vmux.ai/docs");
        assert_eq!(l.links[0].start_col, 4);
        assert_eq!(l.links[0].end_col, 23);
    }

    #[test]
    fn detects_a_slashless_data_uri_whatever_its_case() {
        let mut l = line_of("payload Data:,hello here");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 1);
        assert_eq!(l.links[0].url, "Data:,hello");
    }

    #[test]
    fn trims_trailing_punctuation() {
        let mut l = line_of("docs at https://vmux.ai/docs.");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links[0].url, "https://vmux.ai/docs");
    }

    #[test]
    fn trims_wrapping_parens() {
        let mut l = line_of("(https://vmux.ai/x)");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 1);
        assert_eq!(l.links[0].url, "https://vmux.ai/x");
    }

    #[test]
    fn detects_absolute_path() {
        let mut l = line_of("edit /Users/me/main.rs please");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 1);
        assert_eq!(l.links[0].url, "file:///Users/me/main.rs");
    }

    #[test]
    fn ignores_ascii_art_path_punctuation() {
        let mut line = line_of(r"/ \/ /\\ \\// |/\\| ////");

        let _ = LinkAnnotations::from((None, &mut line));

        assert!(line.links.is_empty());
    }

    #[test]
    fn resolves_relative_path_against_cwd() {
        let mut l = line_of("see crates/foo.rs");
        let _ = LinkAnnotations::from((Some(Path::new("/work")), &mut l));
        assert_eq!(l.links[0].url, "file:///work/crates/foo.rs");
    }

    #[test]
    fn skips_relative_path_without_cwd() {
        let mut l = line_of("see crates/foo.rs");
        let _ = LinkAnnotations::from((None, &mut l));
        assert!(l.links.is_empty());
    }

    #[test]
    fn does_not_treat_bare_filename_as_url() {
        let mut l = line_of("opened foo.txt and Cargo.toml");
        let _ = LinkAnnotations::from((None, &mut l));
        assert!(l.links.is_empty());
    }

    #[test]
    fn ignores_bare_words() {
        let mut l = line_of("hello world this is prose");
        let _ = LinkAnnotations::from((None, &mut l));
        assert!(l.links.is_empty());
    }

    #[test]
    fn multiple_links_one_line() {
        let mut l = line_of("https://a.com and https://b.com");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 2);
        assert_eq!(l.links[0].url, "https://a.com");
        assert_eq!(l.links[1].url, "https://b.com");
    }

    #[test]
    fn wide_chars_shift_columns() {
        let mut l = line_of("あ https://x.io");
        let _ = LinkAnnotations::from((None, &mut l));
        assert_eq!(l.links.len(), 1);
        assert_eq!(l.links[0].start_col, 3);
    }

    #[test]
    fn ignores_disallowed_schemes_in_terminal_output_and_open_requests() {
        let mut line = line_of("bad javascript://%0aalert(1) and vbscript://evil");
        let _ = LinkAnnotations::from((None, &mut line));
        assert!(line.links.is_empty());

        #[derive(Resource, Default)]
        struct Captured(Vec<OpenRequest>);

        fn capture(mut requests: MessageReader<OpenRequest>, mut captured: ResMut<Captured>) {
            for request in requests.read() {
                captured.0.push(request.clone());
            }
        }

        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<OpenRequest>()
            .init_resource::<Captured>()
            .add_observer(term_open)
            .add_systems(Update, capture);
        let webview = app.world_mut().spawn(User).id();

        app.world_mut().trigger(UiEvent::<TermLinkOpenRequest> {
            page: webview,
            payload: TermLinkOpenRequest {
                url: "javascript:alert(1)".into(),
            },
        });
        app.update();
        assert!(app.world().resource::<Captured>().0.is_empty());
    }

    #[test]
    fn preserves_osc8_hyperlinks_alongside_detected_links() {
        let mut line = line_of("click here and https://b.com");
        line.links.push(LinkRange {
            start_col: 0,
            end_col: 9,
            url: "https://osc8.example".into(),
        });
        let _ = LinkAnnotations::from((None, &mut line));
        assert_eq!(line.links.len(), 2);
        assert_eq!(line.links[0].url, "https://osc8.example");
        assert_eq!(line.links[1].url, "https://b.com");
    }
}
