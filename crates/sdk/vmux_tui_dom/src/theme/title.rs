use crate::storage::file::{ProcessTuiDomEnv, TuiDomEnvConfig};

use super::Theme;

impl Theme {
    pub fn shorten_path(text: &str) -> String {
        let home = TuiDomEnvConfig::from(ProcessTuiDomEnv).home;
        let trimmed = home
            .as_deref()
            .and_then(|h| h.to_str())
            .map(|s| s.trim_end_matches('/'));
        match trimmed
            .filter(|s| !s.is_empty())
            .and_then(|h| text.strip_prefix(h))
        {
            Some("") => "~".to_owned(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => text.to_owned(),
        }
    }

    pub fn fit_title(text: &str, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        let shortened = Self::shorten_path(text);
        if Self::display_width(&shortened) <= max_width {
            return shortened;
        }
        if shortened.contains('/') {
            let segments: Vec<&str> = shortened.split('/').filter(|seg| !seg.is_empty()).collect();
            if !segments.is_empty() {
                let mut kept: Vec<&str> = Vec::new();
                let mut width = 2usize;
                for seg in segments.iter().rev() {
                    let seg_w = Self::display_width(seg);
                    let extra = if kept.is_empty() { seg_w } else { seg_w + 1 };
                    if width + extra <= max_width {
                        kept.push(seg);
                        width += extra;
                    } else {
                        break;
                    }
                }
                if !kept.is_empty() {
                    kept.reverse();
                    return format!("…/{}", kept.join("/"));
                }
            }
            Self::truncate_start_ellipsis(&shortened, max_width)
        } else {
            Self::truncate_ellipsis(&shortened, max_width)
        }
    }

    pub fn short_title(raw: &str, max_width: usize) -> String {
        let mut s = raw.trim();
        if let Some(inner) = s
            .strip_prefix("Terminal (")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            s = inner.trim();
        }
        if s.ends_with(')') && !s.contains('(') {
            s = s.trim_end_matches(')').trim();
        }
        if let Some((_, rhs)) = s.split_once(':')
            && !s.contains("://")
            && (rhs.starts_with('/') || rhs.starts_with('~'))
        {
            s = rhs.trim();
        }
        let candidate = if !s.contains("://") && s.contains('/') {
            let trimmed = s.trim_end_matches('/');
            if trimmed == "~" {
                "~"
            } else {
                trimmed
                    .rsplit('/')
                    .find(|seg| !seg.is_empty())
                    .unwrap_or(trimmed)
            }
        } else {
            s
        };
        let label = if candidate.is_empty() { s } else { candidate };
        Self::truncate_ellipsis(label, max_width)
    }
}
