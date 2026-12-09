use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub fn word_occurrences(
        &self,
    ) -> Option<(std::ops::Range<usize>, Vec<std::ops::Range<usize>>)> {
        let text = crate::host::edit::buffer::TextBufferOps(self.buffer).text();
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

    pub fn search_matches(&self) -> Vec<std::ops::Range<usize>> {
        let Some(search) = self.search.query.as_ref() else {
            return Vec::new();
        };
        let text = crate::host::edit::buffer::TextBufferOps(self.buffer).text();
        let mut out = Vec::new();
        let mut byte = 0usize;
        let mut chars = 0usize;
        for r in search.matches(&text) {
            chars += text.get(byte..r.start).unwrap_or_default().chars().count();
            byte = r.start;
            let len = text.get(r.clone()).unwrap_or_default().chars().count();
            out.push(chars..chars + len);
        }
        out
    }

    pub fn cached_search_matches(&self) -> &'w [std::ops::Range<usize>] {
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
            return crate::edit::search::Search::step(cached, from, forward);
        }
        let matches = self.search_matches();
        crate::edit::search::Search::step(&matches, from, forward)
    }

    pub(super) fn word_under_cursor(&self) -> Option<String> {
        let len = crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars();
        if len == 0 {
            return None;
        }
        let head = self.primary().head.min(len - 1);
        let mut start = head;
        while start < len && TextObjectKind::char_class(self.buffer.rope.char(start)) != 1 {
            start += 1;
        }
        if start >= len
            || crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_line(start)
                != crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_line(head)
        {
            return None;
        }
        let mut end = start;
        while start > 0 && TextObjectKind::char_class(self.buffer.rope.char(start - 1)) == 1 {
            start -= 1;
        }
        while end < len && TextObjectKind::char_class(self.buffer.rope.char(end)) == 1 {
            end += 1;
        }
        Some(self.buffer.rope.slice(start..end).chars().collect())
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn set_search(
        &mut self,
        pattern: String,
        forward: bool,
    ) -> (bool, Option<RegisterValue>) {
        if let Some(search) = crate::edit::search::Search::new(&pattern, forward) {
            self.search.query = Some(search);
            self.search.highlight = true;
            self.push_jump();
            if let Some(at) = self.search_step(self.primary().head, false) {
                self.set_caret(at);
            }
        }
        (false, None)
    }

    pub(crate) fn search_word(&mut self, forward: bool) -> (bool, Option<RegisterValue>) {
        if let Some(word) = self.word_under_cursor() {
            let pattern = format!("\\<{}\\>", regex::escape(&word));
            if let Some(search) = crate::edit::search::Search::new(&pattern, forward) {
                self.search.query = Some(search);
                self.search.highlight = true;
                self.push_jump();
                if let Some(at) = self.search_step(self.primary().head, false) {
                    self.set_caret(at);
                }
            }
        }
        (false, None)
    }

    pub(crate) fn clear_search(&mut self) -> (bool, Option<RegisterValue>) {
        self.search.highlight = false;
        (false, None)
    }

    pub fn refresh_search_matches(&mut self) {
        let Some(search) = self.search.query.as_ref() else {
            self.search.cache = None;
            return;
        };
        if self.search.cache.as_ref().is_some_and(|(rev, pattern, _)| {
            *rev == self.revision.current && *pattern == search.pattern
        }) {
            return;
        }
        let rev = self.revision.current;
        let pattern = search.pattern.clone();
        let matches = self.search_matches();
        self.search.cache = Some((rev, pattern, matches));
    }

    pub(crate) fn substitution(
        &mut self,
        range: ExRange,
        pattern: String,
        replacement: String,
        all: bool,
    ) -> (bool, Option<RegisterValue>) {
        (self.substitute(range, &pattern, &replacement, all), None)
    }

    pub(super) fn substitute(
        &mut self,
        range: ExRange,
        pattern: &str,
        replacement: &str,
        all: bool,
    ) -> bool {
        let span = self.ex_range(range);
        if span.start >= span.end {
            return false;
        }
        let Ok(re) = regex::Regex::new(&crate::edit::search::Search::translate(pattern)) else {
            return false;
        };
        let source: String = self.buffer.rope.slice(span.clone()).chars().collect();
        let replacement = SubstituteReplacement(replacement).translate();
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
            return false;
        }
        self.checkpoint(Group::Other);
        self.buf_remove(span.clone());
        self.buf_insert(span.start, &out);
        let at = (span.start + out.chars().count())
            .min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
        self.set_caret(self.first_non_blank(at.saturating_sub(1)));
        true
    }
}

struct SubstituteReplacement<'a>(&'a str);

impl SubstituteReplacement<'_> {
    fn translate(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        let mut chars = self.0.chars();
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
        out
    }
}
