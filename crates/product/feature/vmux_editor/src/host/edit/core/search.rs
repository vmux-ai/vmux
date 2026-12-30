use super::history::CheckpointRecorded;
use super::marks::JumpPushed;
use super::*;
use crate::edit::search::{Search, SearchStep, TranslatedPattern};
use crate::edit::text_object::CharClass;
use crate::host::editing::document::{
    SearchCleared, SearchMatchesRefreshed, SearchSet, SubstitutionApplied, WordSearched,
};

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub fn word_occurrences(&self) -> Option<(Range<usize>, Vec<Range<usize>>)> {
        let text = self.buffer.rope.to_string();
        let chars: Vec<char> = text.chars().collect();
        let caret = self.primary().head.min(chars.len());
        let word = |i: usize| chars[i].is_alphanumeric() || chars[i] == '_';

        let mut start = caret;
        while start > 0 && word(start - 1) {
            start -= 1;
        }
        let mut end = caret;
        while end < chars.len() && word(end) {
            end += 1;
        }
        if start == end {
            return None;
        }
        let needle = &chars[start..end];

        let mut found = Vec::new();
        let mut at = 0;
        while at + needle.len() <= chars.len() {
            let matches = chars[at..at + needle.len()] == *needle;
            let bounded = (at == 0 || !word(at - 1))
                && (at + needle.len() == chars.len() || !word(at + needle.len()));
            if matches && bounded {
                found.push(at..at + needle.len());
                at += needle.len();
                continue;
            }
            at += 1;
        }
        if found.is_empty() {
            return None;
        }
        Some((start..end, found))
    }

    pub fn search_matches(&self) -> Vec<Range<usize>> {
        let Some(search) = self.search.query.as_ref() else {
            return Vec::new();
        };
        let text = self.buffer.rope.to_string();
        let mut out = Vec::new();
        let mut byte = 0usize;
        let mut chars = 0usize;
        for matched in search.regex.find_iter(&text) {
            let r = matched.range();
            chars += text.get(byte..r.start).unwrap_or_default().chars().count();
            byte = r.start;
            let len = text.get(r.clone()).unwrap_or_default().chars().count();
            out.push(chars..chars + len);
        }
        out
    }

    pub fn cached_search_matches(&self) -> &'w [Range<usize>] {
        match self.search.cache.as_ref() {
            Some((_, _, matches)) => matches,
            None => &[],
        }
    }

    pub(super) fn search_step(&self, from: usize, reverse: bool) -> Option<usize> {
        let search = self.search.query.as_ref()?;
        let forward = search.forward != reverse;
        if let Some((rev, pattern, cached)) = self.search.cache.as_ref()
            && *rev == self.revision.current
            && *pattern == search.pattern
        {
            return SearchStep::from((cached.as_slice(), from, forward)).0;
        }
        let matches = self.search_matches();
        SearchStep::from((matches.as_slice(), from, forward)).0
    }

    pub(super) fn word_under_cursor(&self) -> Option<String> {
        let len = CharLen::from(&self.buffer.rope).0;
        if len == 0 {
            return None;
        }
        let is_word = |i| {
            CharAt::from((&self.buffer.rope, i))
                .0
                .is_some_and(|c| CharClass::from(c).0 == 1)
        };
        let head = self.primary().head.min(len - 1);
        let mut start = head;
        while start < len && !is_word(start) {
            start += 1;
        }
        if start >= len
            || CharLine::from((self.buffer, start)).0 != CharLine::from((self.buffer, head)).0
        {
            return None;
        }
        let mut end = start;
        while start > 0 && is_word(start - 1) {
            start -= 1;
        }
        while end < len && is_word(end) {
            end += 1;
        }
        Some(RopeSlice::from((&self.buffer.rope, start..end)).to_string())
    }
}

impl From<(&mut EditCoreItem<'_, '_>, String, bool)> for SearchSet {
    fn from((core, pattern, forward): (&mut EditCoreItem<'_, '_>, String, bool)) -> Self {
        if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
            core.search.query = Some(search);
            core.search.highlight = true;
            let _ = JumpPushed::from(&mut *core);
            if let Some(at) = core.search_step(core.primary().head, false) {
                core.set_caret(at);
            }
        }
        Self((false, None))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool)> for WordSearched {
    fn from((core, forward): (&mut EditCoreItem<'_, '_>, bool)) -> Self {
        if let Some(word) = core.word_under_cursor() {
            let pattern = format!("\\<{}\\>", regex::escape(&word));
            if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
                core.search.query = Some(search);
                core.search.highlight = true;
                let _ = JumpPushed::from(&mut *core);
                if let Some(at) = core.search_step(core.primary().head, false) {
                    core.set_caret(at);
                }
            }
        }
        Self((false, None))
    }
}

impl From<&mut EditCoreItem<'_, '_>> for SearchCleared {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        core.search.highlight = false;
        Self(false)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for SearchMatchesRefreshed {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let Some(search) = core.search.query.as_ref() else {
            core.search.cache = None;
            return Self;
        };
        if core.search.cache.as_ref().is_some_and(|(rev, pattern, _)| {
            *rev == core.revision.current && *pattern == search.pattern
        }) {
            return Self;
        }
        let rev = core.revision.current;
        let pattern = search.pattern.clone();
        let matches = core.search_matches();
        core.search.cache = Some((rev, pattern, matches));
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, ExRange, &str, &str, bool)> for SubstitutionApplied {
    fn from(
        (core, range, pattern, replacement, all): (
            &mut EditCoreItem<'_, '_>,
            ExRange,
            &str,
            &str,
            bool,
        ),
    ) -> Self {
        let span = core.ex_range(range);
        if span.start >= span.end {
            return Self((false, None));
        }
        let Ok(re) = regex::Regex::new(&TranslatedPattern::from(pattern).0) else {
            return Self((false, None));
        };
        let source = RopeSlice::from((&core.buffer.rope, span.clone())).to_string();
        let replacement = SubstituteReplacement::from(replacement).0;
        let mut out = String::with_capacity(source.len());
        for raw_line in source.split_inclusive('\n') {
            let (body, ending) = if let Some(stripped) = raw_line.strip_suffix("\r\n") {
                (stripped, "\r\n")
            } else if let Some(stripped) = raw_line.strip_suffix('\n') {
                (stripped, "\n")
            } else {
                (raw_line, "")
            };
            if all {
                out.push_str(&re.replace_all(body, replacement.as_str()));
            } else {
                out.push_str(&re.replace(body, replacement.as_str()));
            }
            out.push_str(ending);
        }
        if out == source {
            return Self((false, None));
        }
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        core.buf_remove(span.clone());
        core.buf_insert(span.start, &out);
        let at = (span.start + out.chars().count()).min(CharLen::from(&core.buffer.rope).0);
        core.set_caret(core.first_non_blank(at.saturating_sub(1)));
        Self((true, None))
    }
}

struct SubstituteReplacement(String);

impl From<&str> for SubstituteReplacement {
    fn from(input: &str) -> Self {
        let mut out = String::with_capacity(input.len());
        let mut chars = input.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '$' => out.push_str("$$"),
                '&' => out.push_str("${0}"),
                '\\' => match chars.next() {
                    Some('&') => out.push('&'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(digit @ '1'..='9') => {
                        out.push_str("${");
                        out.push(digit);
                        out.push('}');
                    }
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                },
                other => out.push(other),
            }
        }
        Self(out)
    }
}
