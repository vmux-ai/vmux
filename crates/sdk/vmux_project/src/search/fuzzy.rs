use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuzzyMatch {
    pub score: i32,
    pub indices: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuzzyMatcher {
    terms: Vec<String>,
    pub mask: u64,
}

pub(super) struct CharMask(pub(super) u64);

impl From<&str> for CharMask {
    fn from(folded: &str) -> Self {
        let mut held = 0u64;
        for ch in folded.chars() {
            if ch.is_ascii_lowercase() {
                held |= 1u64 << (ch as u8 - b'a');
            } else if ch.is_ascii_digit() {
                held |= 1u64 << (26 + ch as u8 - b'0');
            }
        }
        Self(held)
    }
}

impl TryFrom<(&FuzzyMatcher, &str, u64)> for FuzzyMatch {
    type Error = ();

    fn try_from((matcher, folded, candidate_mask): (&FuzzyMatcher, &str, u64)) -> Result<Self, ()> {
        if candidate_mask & matcher.mask != matcher.mask {
            return Err(());
        }
        let mut score = 0i32;
        for term in &matcher.terms {
            score += TermMatcher::from((folded, term.as_str(), None))
                .0
                .ok_or(())?;
        }
        Ok(Self {
            score,
            indices: Vec::new(),
        })
    }
}

impl From<&str> for FuzzyMatcher {
    fn from(query: &str) -> Self {
        let mut terms = Vec::new();
        let mut mask = 0u64;
        for term in query.split_whitespace() {
            let lowered = term.to_lowercase();
            mask |= CharMask::from(lowered.as_str()).0;
            terms.push(lowered);
        }
        Self { terms, mask }
    }
}

impl TryFrom<(&FuzzyMatcher, &str)> for FuzzyMatch {
    type Error = ();

    fn try_from((matcher, candidate): (&FuzzyMatcher, &str)) -> Result<Self, Self::Error> {
        let lowered = candidate.to_lowercase();
        let candidate_mask = CharMask::from(lowered.as_str()).0;
        if candidate_mask & matcher.mask != matcher.mask {
            return Err(());
        }
        let mut score = 0i32;
        let mut indices = Vec::new();
        for term in &matcher.terms {
            score += TermMatcher::from((lowered.as_str(), term.as_str(), Some(&mut indices)))
                .0
                .ok_or(())?;
        }
        indices.sort_unstable();
        indices.dedup();
        Ok(Self { score, indices })
    }
}

struct TermMatcher(Option<i32>);

impl From<(&str, &str, Option<&mut Vec<usize>>)> for TermMatcher {
    fn from((haystack, needle, mut indices): (&str, &str, Option<&mut Vec<usize>>)) -> Self {
        if needle.is_empty() {
            return Self(Some(0));
        }
        let (basename, base_char_offset) = match haystack.rfind('/') {
            Some(slash) => {
                let tail = haystack.get(slash + 1..).unwrap_or(haystack);
                let offset = haystack
                    .get(..slash + 1)
                    .map_or(0, |head| head.chars().count());
                (tail, offset)
            }
            None => (haystack, 0),
        };
        let mut base = if let Some(byte_pos) = basename.find(needle) {
            let prefix_chars = basename
                .get(..byte_pos)
                .map_or(0, |head| head.chars().count());
            let start = base_char_offset + prefix_chars;
            let len = needle.chars().count();
            if let Some(out) = indices {
                for idx in start..start + len {
                    out.push(idx);
                }
            }
            let consecutive = len.saturating_sub(1) as i32 * 12;
            let boundary = if start == 0 {
                10
            } else if byte_pos == 0
                || basename
                    .get(..byte_pos)
                    .and_then(|head| head.chars().next_back())
                    .is_some_and(|ch| matches!(ch, '/' | '_' | '-' | '.' | ' '))
            {
                8
            } else {
                0
            };
            consecutive + boundary
        } else {
            let mut remaining = needle.chars();
            let Some(mut wanted) = remaining.next() else {
                return Self(Some(0));
            };
            let mut matched = Vec::new();
            let mut score = 0i32;
            let mut previous_end: Option<usize> = None;
            let mut previous_char: Option<char> = None;
            let mut finished = false;
            for (at, ch) in haystack.chars().enumerate() {
                if ch == wanted {
                    score += match previous_end {
                        Some(previous) if previous + 1 == at => 12,
                        Some(previous) => -((at - previous - 1).min(8usize) as i32),
                        None => 0,
                    };
                    if at == 0 {
                        score += 10;
                    } else if previous_char
                        .is_some_and(|ch| matches!(ch, '/' | '_' | '-' | '.' | ' '))
                    {
                        score += 8;
                    }
                    if indices.is_some() {
                        matched.push(at);
                    }
                    previous_end = Some(at);
                    let Some(next) = remaining.next() else {
                        if let Some(out) = indices.as_deref_mut() {
                            out.extend(matched);
                        }
                        finished = true;
                        break;
                    };
                    wanted = next;
                }
                previous_char = Some(ch);
            }
            if !finished {
                return Self(None);
            }
            score
        };
        if basename.contains(needle) {
            base += 60;
        }
        if basename.starts_with(needle) {
            base += 40;
        }
        if basename == needle {
            base += 20;
        }
        base -= (haystack.len() / 16) as i32;
        Self(Some(base))
    }
}
