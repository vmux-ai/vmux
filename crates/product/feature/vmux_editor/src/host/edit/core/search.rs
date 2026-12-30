use super::history::CheckpointRecorded;
use super::marks::JumpPushed;
use super::ranges::ResolvedExRange;
use super::*;
use crate::edit::motion::FirstNonBlank;
use crate::edit::search::{Search, SearchStep, TranslatedPattern};
use crate::edit::text_object::CharClass;
use crate::host::editing::document::{
    SearchCleared, SearchMatchesRefreshed, SearchSet, SubstitutionApplied, WordSearched,
};

#[derive(Clone, Copy)]
pub(super) struct WordOccurrences;

impl
    From<(
        &TextBuffer,
        &Carets,
        &mut Option<(Range<usize>, Vec<Range<usize>>)>,
    )> for WordOccurrences
{
    fn from(
        (buffer, carets, out): (
            &TextBuffer,
            &Carets,
            &mut Option<(Range<usize>, Vec<Range<usize>>)>,
        ),
    ) -> Self {
        let text = buffer.rope.to_string();
        let chars: Vec<char> = text.chars().collect();
        let caret = PrimarySelection::from(carets).0.head.min(chars.len());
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
            *out = None;
            return Self;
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
        *out = (!found.is_empty()).then_some((start..end, found));
        Self
    }
}

pub(super) struct SearchMatches(pub(super) Vec<Range<usize>>);

impl From<(&TextBuffer, &SearchState)> for SearchMatches {
    fn from((buffer, search): (&TextBuffer, &SearchState)) -> Self {
        let Some(search) = search.query.as_ref() else {
            return Self(Vec::new());
        };
        let text = buffer.rope.to_string();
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
        Self(out)
    }
}

pub(super) struct NextSearchMatch(pub(super) Option<usize>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, usize, bool)> for NextSearchMatch {
    fn from((core, from, reverse): (&EditCoreReadOnlyItem<'_, '_>, usize, bool)) -> Self {
        let Some(search) = core.search.query.as_ref() else {
            return Self(None);
        };
        let forward = search.forward != reverse;
        if let Some((rev, pattern, cached)) = core.search.cache.as_ref()
            && *rev == core.revision.current
            && *pattern == search.pattern
        {
            return Self(SearchStep::from((cached.as_slice(), from, forward)).0);
        }
        let matches = SearchMatches::from((core.buffer, core.search)).0;
        Self(SearchStep::from((matches.as_slice(), from, forward)).0)
    }
}

pub(super) struct WordUnderCursor(pub(super) Option<String>);

impl From<(&TextBuffer, &Carets)> for WordUnderCursor {
    fn from((buffer, carets): (&TextBuffer, &Carets)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        if len == 0 {
            return Self(None);
        }
        let is_word = |i| {
            CharAt::from((&buffer.rope, i))
                .0
                .is_some_and(|c| CharClass::from(c).0 == 1)
        };
        let head = PrimarySelection::from(carets).0.head.min(len - 1);
        let mut start = head;
        while start < len && !is_word(start) {
            start += 1;
        }
        if start >= len || CharLine::from((buffer, start)).0 != CharLine::from((buffer, head)).0 {
            return Self(None);
        }
        let mut end = start;
        while start > 0 && is_word(start - 1) {
            start -= 1;
        }
        while end < len && is_word(end) {
            end += 1;
        }
        Self(Some(
            RopeSlice::from((&buffer.rope, start..end)).to_string(),
        ))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, String, bool)> for SearchSet {
    fn from((core, pattern, forward): (&mut EditCoreItem<'_, '_>, String, bool)) -> Self {
        if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
            core.search.query = Some(search);
            core.search.highlight = true;
            let _ = JumpPushed::from(&mut *core);
            let head = PrimarySelection::from(&*core.carets).0.head;
            let at = {
                let view = EditCoreReadOnlyItem::from(&*core);
                NextSearchMatch::from((&view, head, false)).0
            };
            if let Some(at) = at {
                let _ = CaretSet::from((&mut *core, at));
            }
        }
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool)> for WordSearched {
    fn from((core, forward): (&mut EditCoreItem<'_, '_>, bool)) -> Self {
        if let Some(word) = WordUnderCursor::from((&*core.buffer, &*core.carets)).0 {
            let pattern = format!("\\<{}\\>", regex::escape(&word));
            if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
                core.search.query = Some(search);
                core.search.highlight = true;
                let _ = JumpPushed::from(&mut *core);
                let head = PrimarySelection::from(&*core.carets).0.head;
                let at = {
                    let view = EditCoreReadOnlyItem::from(&*core);
                    NextSearchMatch::from((&view, head, false)).0
                };
                if let Some(at) = at {
                    let _ = CaretSet::from((&mut *core, at));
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
        let matches = SearchMatches::from((&*core.buffer, &*core.search)).0;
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
        let span = ResolvedExRange::from((&*core.buffer, &*core.carets, range)).0;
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
        let _ = BufferRemoved::from((&mut *core, span.clone()));
        let _ = BufferInserted::from((&mut *core, span.start, out.as_str()));
        let at = (span.start + out.chars().count()).min(CharLen::from(&core.buffer.rope).0);
        let target = FirstNonBlank::from((&*core.buffer, at.saturating_sub(1))).0;
        let _ = CaretSet::from((&mut *core, target));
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
