use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuzzyMatch {
    pub score: i32,
    pub indices: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuzzyMatcher {
    terms: Vec<String>,
    mask: u64,
}

impl FuzzyMatcher {
    pub fn new(query: &str) -> Self {
        let mut terms = Vec::new();
        let mut mask = 0u64;
        for term in query.split_whitespace() {
            let lowered = term.to_lowercase();
            mask |= Self::mask_for(&lowered);
            terms.push(lowered);
        }
        Self { terms, mask }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn mask(&self) -> u64 {
        self.mask
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    pub fn mask_for(folded: &str) -> u64 {
        let mut held = 0u64;
        for ch in folded.chars() {
            if ch.is_ascii_lowercase() {
                held |= 1u64 << (ch as u8 - b'a');
            } else if ch.is_ascii_digit() {
                held |= 1u64 << (26 + ch as u8 - b'0');
            }
        }
        held
    }

    pub fn score_folded(&self, folded: &str, candidate_mask: u64) -> Option<i32> {
        if candidate_mask & self.mask != self.mask {
            return None;
        }
        let mut total = 0i32;
        for term in &self.terms {
            total += TermMatcher(folded).score(term, None)?;
        }
        Some(total)
    }

    pub fn match_text(&self, candidate: &str) -> Option<FuzzyMatch> {
        let lowered = candidate.to_lowercase();
        let candidate_mask = Self::mask_for(&lowered);
        if candidate_mask & self.mask != self.mask {
            return None;
        }
        let mut score = 0i32;
        let mut indices = Vec::new();
        for term in &self.terms {
            score += TermMatcher(&lowered).score(term, Some(&mut indices))?;
        }
        indices.sort_unstable();
        indices.dedup();
        Some(FuzzyMatch { score, indices })
    }

    pub fn compare(left: (i32, &str), right: (i32, &str)) -> Ordering {
        right
            .0
            .cmp(&left.0)
            .then(left.1.len().cmp(&right.1.len()))
            .then(left.1.cmp(right.1))
    }
}

struct TermMatcher<'a>(&'a str);

impl TermMatcher<'_> {
    fn score(&self, needle: &str, indices: Option<&mut Vec<usize>>) -> Option<i32> {
        if needle.is_empty() {
            return Some(0);
        }
        let (basename, base_char_offset) = match self.0.rfind('/') {
            Some(slash) => {
                let tail = self.0.get(slash + 1..).unwrap_or(self.0);
                let offset = self
                    .0
                    .get(..slash + 1)
                    .map_or(0, |head| head.chars().count());
                (tail, offset)
            }
            None => (self.0, 0),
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
                    .is_some_and(Self::is_boundary)
            {
                8
            } else {
                0
            };
            consecutive + boundary
        } else {
            self.walk(needle, indices)?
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
        base -= (self.0.len() / 16) as i32;
        Some(base)
    }

    fn walk(&self, needle: &str, mut indices: Option<&mut Vec<usize>>) -> Option<i32> {
        let mut remaining = needle.chars();
        let Some(mut wanted) = remaining.next() else {
            return Some(0);
        };
        let mut matched = Vec::new();
        let mut score = 0i32;
        let mut previous_end: Option<usize> = None;
        let mut previous_char: Option<char> = None;
        for (at, ch) in self.0.chars().enumerate() {
            if ch == wanted {
                score += match previous_end {
                    Some(previous) if previous + 1 == at => 12,
                    Some(previous) => -((at - previous - 1).min(8usize) as i32),
                    None => 0,
                };
                if at == 0 {
                    score += 10;
                } else if previous_char.is_some_and(Self::is_boundary) {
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
                    return Some(score);
                };
                wanted = next;
            }
            previous_char = Some(ch);
        }
        None
    }

    fn is_boundary(ch: char) -> bool {
        matches!(ch, '/' | '_' | '-' | '.' | ' ')
    }
}
