use super::Theme;

impl Theme {
    pub fn fit_title(text: &str, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        if Self::display_width(text) <= max_width {
            return text.to_owned();
        }
        if text.contains('/') {
            let segments: Vec<&str> = text.split('/').filter(|seg| !seg.is_empty()).collect();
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
            if max_width == 1 {
                return "…".to_owned();
            }
            let mut plain = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '\x1b' && chars.peek() == Some(&'[') {
                    chars.next();
                    for esc in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&esc) {
                            break;
                        }
                    }
                    continue;
                }
                plain.push(ch);
            }
            let limit = max_width - 1;
            let mut kept = Vec::new();
            let mut width = 0usize;
            for ch in plain.chars().rev() {
                let w = Self::char_width(ch);
                if width + w > limit {
                    break;
                }
                kept.push(ch);
                width += w;
            }
            kept.reverse();
            let mut out = String::with_capacity(kept.len() + 3);
            out.push('…');
            for ch in kept {
                out.push(ch);
            }
            out
        } else {
            Self::truncate_ellipsis(text, max_width)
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
