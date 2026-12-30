use std::ops::Range;

use crate::edit::buffer::TextBuffer;
use crate::host::edit::buffer::{BufferCoords, LineLength, LineStart};
use crate::rope::{CharAt, CharLen, LineCount, RopeSlice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextObjectKind {
    Word,
    BigWord,
    Sentence,
    Paragraph,
    Paren,
    Bracket,
    Brace,
    Angle,
    DoubleQuote,
    SingleQuote,
    BackQuote,
    Tag,
}

pub(crate) struct CharClass(pub(crate) u8);

impl From<char> for CharClass {
    fn from(character: char) -> Self {
        Self(if character.is_whitespace() {
            0
        } else if character.is_alphanumeric() || character == '_' {
            1
        } else {
            2
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextObject {
    pub kind: TextObjectKind,
    pub around: bool,
    pub count: usize,
}

pub(crate) struct TextObjectSpan(pub(crate) Option<Range<usize>>);

impl From<(TextObject, &TextBuffer, usize)> for TextObjectSpan {
    fn from((object, buffer, head): (TextObject, &TextBuffer, usize)) -> Self {
        let count = object.count.max(1);
        Self(match object.kind {
            TextObjectKind::Word => WordSpan::from((buffer, head, false, object.around)).0,
            TextObjectKind::BigWord => WordSpan::from((buffer, head, true, object.around)).0,
            TextObjectKind::Sentence => SentenceSpan::from((buffer, head, object.around)).0,
            TextObjectKind::Paragraph => ParagraphSpan::from((buffer, head, object.around)).0,
            TextObjectKind::Tag => TagSpan::from((buffer, head, object.around)).0,
            TextObjectKind::Paren
            | TextObjectKind::Bracket
            | TextObjectKind::Brace
            | TextObjectKind::Angle => {
                let (open, close) = match object.kind {
                    TextObjectKind::Paren => ('(', ')'),
                    TextObjectKind::Bracket => ('[', ']'),
                    TextObjectKind::Brace => ('{', '}'),
                    _ => ('<', '>'),
                };
                let Some((open, close)) = EnclosingPair::from((buffer, head, open, close, count)).0
                else {
                    return Self(None);
                };
                Some(if object.around {
                    open..close + 1
                } else {
                    open + 1..close
                })
            }
            TextObjectKind::DoubleQuote
            | TextObjectKind::SingleQuote
            | TextObjectKind::BackQuote => {
                let quote = match object.kind {
                    TextObjectKind::DoubleQuote => '"',
                    TextObjectKind::SingleQuote => '\'',
                    _ => '`',
                };
                let Some((open, close)) = QuotedPair::from((buffer, head, quote)).0 else {
                    return Self(None);
                };
                Some(if object.around {
                    open..close + 1
                } else {
                    open + 1..close
                })
            }
        })
    }
}

struct WordSpan(Option<Range<usize>>);

impl From<(&TextBuffer, usize, bool, bool)> for WordSpan {
    fn from((buf, head, big, around): (&TextBuffer, usize, bool, bool)) -> Self {
        let len = CharLen::from(&buf.rope).0;
        if len == 0 {
            return Self(None);
        }
        let head = head.min(len - 1);
        let char_at = |i: usize| CharAt::from((&buf.rope, i)).0.unwrap_or('\n');
        let class_at = |i: usize| -> u8 {
            match char_at(i) {
                '\n' => 0,
                c if big => u8::from(!c.is_whitespace()),
                c => CharClass::from(c).0,
            }
        };
        let base = class_at(head);
        let mut start = head;
        while start > 0 && class_at(start - 1) == base && char_at(start - 1) != '\n' {
            start -= 1;
        }
        let mut end = head + 1;
        while end < len && class_at(end) == base && char_at(end) != '\n' {
            end += 1;
        }
        if !around {
            return Self(Some(start..end));
        }
        let mut trailing = end;
        while trailing < len && char_at(trailing) != '\n' && class_at(trailing) == 0 {
            trailing += 1;
        }
        if trailing > end {
            return Self(Some(start..trailing));
        }
        let mut leading = start;
        while leading > 0 && char_at(leading - 1) != '\n' && class_at(leading - 1) == 0 {
            leading -= 1;
        }
        Self(Some(leading..end))
    }
}

struct SentenceSpan(Option<Range<usize>>);

impl From<(&TextBuffer, usize, bool)> for SentenceSpan {
    fn from((buf, head, around): (&TextBuffer, usize, bool)) -> Self {
        let len = CharLen::from(&buf.rope).0;
        if len == 0 {
            return Self(None);
        }
        let head = head.min(len - 1);
        let char_at = |i: usize| CharAt::from((&buf.rope, i)).0.unwrap_or('\0');
        let terminator = |i: usize| matches!(char_at(i), '.' | '!' | '?');
        let mut start = head;
        while start > 0 {
            let prev = start - 1;
            if char_at(prev).is_whitespace()
                && prev > 0
                && terminator(prev - 1)
                && prev.saturating_sub(1) < head
            {
                break;
            }
            if char_at(prev) == '\n' && prev > 0 && char_at(prev - 1) == '\n' {
                break;
            }
            start = prev;
        }
        let mut end = head;
        while end < len && !terminator(end) {
            end += 1;
        }
        if end < len {
            end += 1;
        }
        if around {
            while end < len && char_at(end) == ' ' {
                end += 1;
            }
        }
        Self((start < end).then_some(start..end))
    }
}

struct ParagraphSpan(Option<Range<usize>>);

impl From<(&TextBuffer, usize, bool)> for ParagraphSpan {
    fn from((buf, head, around): (&TextBuffer, usize, bool)) -> Self {
        let total = LineCount::from(&buf.rope).0;
        let BufferCoords(line, _) = (buf, head).into();
        let blank = |l: usize| LineLength::from((buf, l)).0 == 0;
        let base = blank(line);
        let mut first = line;
        while first > 0 && blank(first - 1) == base {
            first -= 1;
        }
        let mut last = line;
        while last + 1 < total && blank(last + 1) == base {
            last += 1;
        }
        if around {
            while last + 1 < total && blank(last + 1) != base {
                last += 1;
            }
        }
        let start = LineStart::from((buf, first)).0;
        let end = if last + 1 < total {
            LineStart::from((buf, last + 1)).0
        } else {
            CharLen::from(&buf.rope).0
        };
        Self((start < end).then_some(start..end))
    }
}

struct EnclosingPair(Option<(usize, usize)>);

impl From<(&TextBuffer, usize, char, char, usize)> for EnclosingPair {
    fn from((buf, head, open, close, count): (&TextBuffer, usize, char, char, usize)) -> Self {
        let Some(mut found) = MatchingPair::from((buf, head, open, close)).0 else {
            return Self(None);
        };
        for _ in 1..count {
            if found.0 == 0 {
                break;
            }
            let Some(next) = MatchingPair::from((buf, found.0 - 1, open, close)).0 else {
                return Self(None);
            };
            found = next;
        }
        Self(Some(found))
    }
}

struct MatchingPair(Option<(usize, usize)>);

impl From<(&TextBuffer, usize, char, char)> for MatchingPair {
    fn from((buf, head, open, close): (&TextBuffer, usize, char, char)) -> Self {
        let len = CharLen::from(&buf.rope).0;
        if len == 0 {
            return Self(None);
        }
        let head = head.min(len - 1);
        let open_at = if CharAt::from((&buf.rope, head)).0 == Some(open) {
            Some(head)
        } else {
            let mut depth = 0i32;
            let mut found = None;
            let mut i = head as i64;
            while i >= 0 {
                let c = CharAt::from((&buf.rope, i as usize)).0.unwrap_or('\0');
                if c == close && i as usize != head {
                    depth += 1;
                } else if c == open {
                    if depth == 0 {
                        found = Some(i as usize);
                        break;
                    }
                    depth -= 1;
                }
                i -= 1;
            }
            found
        };
        let Some(open_at) = open_at else {
            return Self(None);
        };
        let mut depth = 0i32;
        let mut j = open_at + 1;
        while j < len {
            let c = CharAt::from((&buf.rope, j)).0.unwrap_or('\0');
            if c == open {
                depth += 1;
            } else if c == close {
                if depth == 0 {
                    return Self(Some((open_at, j)));
                }
                depth -= 1;
            }
            j += 1;
        }
        Self(None)
    }
}

struct QuotedPair(Option<(usize, usize)>);

impl From<(&TextBuffer, usize, char)> for QuotedPair {
    fn from((buf, head, q): (&TextBuffer, usize, char)) -> Self {
        let BufferCoords(line, _) = (buf, head).into();
        let base = LineStart::from((buf, line)).0;
        let len = LineLength::from((buf, line)).0;
        let mut marks = Vec::new();
        let mut i = 0;
        while i < len {
            let c = CharAt::from((&buf.rope, base + i)).0.unwrap_or('\0');
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                marks.push(base + i);
            }
            i += 1;
        }
        Self(
            marks
                .chunks(2)
                .find(|pair| pair.len() == 2 && head <= pair[1])
                .map(|pair| (pair[0], pair[1])),
        )
    }
}

struct TagSpan(Option<Range<usize>>);

impl From<(&TextBuffer, usize, bool)> for TagSpan {
    fn from((buf, head, around): (&TextBuffer, usize, bool)) -> Self {
        let len = CharLen::from(&buf.rope).0;
        let mut stack: Vec<(String, usize, usize)> = Vec::new();
        let mut spans: Vec<(Range<usize>, Range<usize>)> = Vec::new();
        let mut i = 0;
        while i < len {
            if CharAt::from((&buf.rope, i)).0 != Some('<') {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < len && CharAt::from((&buf.rope, j)).0 != Some('>') {
                j += 1;
            }
            if j >= len {
                break;
            }
            let raw = RopeSlice::from((&buf.rope, i + 1..j)).to_string();
            let self_closing = raw.ends_with('/');
            let closing = raw.starts_with('/');
            let name: String = raw
                .trim_start_matches('/')
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '/')
                .collect();
            if !name.is_empty() {
                if closing {
                    if let Some(pos) = stack.iter().rposition(|(n, _, _)| *n == name) {
                        let (_, open_start, inner_start) = stack.remove(pos);
                        stack.truncate(pos);
                        spans.push((open_start..j + 1, inner_start..i));
                    }
                } else if !self_closing {
                    stack.push((name, i, j + 1));
                }
            }
            i = j + 1;
        }
        Self(
            spans
                .into_iter()
                .filter(|(outer, _)| outer.contains(&head))
                .min_by_key(|(outer, _)| outer.end - outer.start)
                .map(|(outer, inner)| if around { outer } else { inner }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    impl TextObject {
        fn buf(text: &str) -> TextBuffer {
            TextBuffer::from((PathBuf::from("a.txt"), "Plain Text".into(), text))
        }

        fn slice(text: &str, head: usize, kind: TextObjectKind, around: bool) -> Option<String> {
            let b = Self::buf(text);
            let r = TextObjectSpan::from((
                Self {
                    kind,
                    around,
                    count: 1,
                },
                &b,
                head,
            ))
            .0?;
            Some(RopeSlice::from((&b.rope, r)).to_string())
        }
    }

    #[test]
    fn inner_word_stops_at_class_boundaries() {
        assert_eq!(
            TextObject::slice("foo bar", 1, TextObjectKind::Word, false).as_deref(),
            Some("foo")
        );
        assert_eq!(
            TextObject::slice("foo.bar", 1, TextObjectKind::Word, false).as_deref(),
            Some("foo")
        );
        assert_eq!(
            TextObject::slice("foo.bar", 3, TextObjectKind::Word, false).as_deref(),
            Some(".")
        );
    }

    #[test]
    fn around_word_takes_trailing_then_leading_space() {
        assert_eq!(
            TextObject::slice("foo bar", 1, TextObjectKind::Word, true).as_deref(),
            Some("foo ")
        );
        assert_eq!(
            TextObject::slice("foo bar", 5, TextObjectKind::Word, true).as_deref(),
            Some(" bar")
        );
    }

    #[test]
    fn big_word_spans_punctuation() {
        assert_eq!(
            TextObject::slice("foo.bar baz", 1, TextObjectKind::BigWord, false).as_deref(),
            Some("foo.bar")
        );
    }

    #[test]
    fn bracket_objects_respect_nesting() {
        assert_eq!(
            TextObject::slice("a(b(c)d)e", 4, TextObjectKind::Paren, false).as_deref(),
            Some("c")
        );
        assert_eq!(
            TextObject::slice("a(b(c)d)e", 2, TextObjectKind::Paren, false).as_deref(),
            Some("b(c)d")
        );
        assert_eq!(
            TextObject::slice("a(b(c)d)e", 2, TextObjectKind::Paren, true).as_deref(),
            Some("(b(c)d)")
        );
    }

    #[test]
    fn counted_bracket_object_walks_outward() {
        let b = TextObject::buf("a(b(c)d)e");
        let r = TextObjectSpan::from((
            TextObject {
                kind: TextObjectKind::Paren,
                around: false,
                count: 2,
            },
            &b,
            4,
        ))
        .0
        .unwrap();
        let got = RopeSlice::from((&b.rope, r)).to_string();
        assert_eq!(got, "b(c)d");
    }

    #[test]
    fn cursor_on_a_delimiter_selects_that_pair() {
        assert_eq!(
            TextObject::slice("a(bc)d", 1, TextObjectKind::Paren, false).as_deref(),
            Some("bc")
        );
        assert_eq!(
            TextObject::slice("a(bc)d", 4, TextObjectKind::Paren, false).as_deref(),
            Some("bc")
        );
    }

    #[test]
    fn quote_objects_pair_left_to_right() {
        assert_eq!(
            TextObject::slice("say \"hi\" now", 6, TextObjectKind::DoubleQuote, false).as_deref(),
            Some("hi")
        );
        assert_eq!(
            TextObject::slice("say \"hi\" now", 0, TextObjectKind::DoubleQuote, true).as_deref(),
            Some("\"hi\"")
        );
    }

    #[test]
    fn escaped_quotes_do_not_split_the_span() {
        assert_eq!(
            TextObject::slice("x \"a\\\"b\" y", 3, TextObjectKind::DoubleQuote, false).as_deref(),
            Some("a\\\"b")
        );
    }

    #[test]
    fn paragraph_objects_use_blank_line_boundaries() {
        let text = "one\ntwo\n\nthree\n";
        assert_eq!(
            TextObject::slice(text, 0, TextObjectKind::Paragraph, false).as_deref(),
            Some("one\ntwo\n")
        );
        assert_eq!(
            TextObject::slice(text, 0, TextObjectKind::Paragraph, true).as_deref(),
            Some("one\ntwo\n\n")
        );
    }

    #[test]
    fn tag_objects_pick_the_innermost_match() {
        let text = "<a><b>hi</b></a>";
        assert_eq!(
            TextObject::slice(text, 7, TextObjectKind::Tag, false).as_deref(),
            Some("hi")
        );
        assert_eq!(
            TextObject::slice(text, 7, TextObjectKind::Tag, true).as_deref(),
            Some("<b>hi</b>")
        );
    }

    #[test]
    fn self_closing_tags_are_not_opened() {
        let text = "<a>x<br/>y</a>";
        assert_eq!(
            TextObject::slice(text, 5, TextObjectKind::Tag, false).as_deref(),
            Some("x<br/>y")
        );
    }

    #[test]
    fn sentence_object_covers_one_sentence() {
        let text = "One two. Three four. Five.";
        assert_eq!(
            TextObject::slice(text, 10, TextObjectKind::Sentence, false).as_deref(),
            Some("Three four.")
        );
        assert_eq!(
            TextObject::slice(text, 10, TextObjectKind::Sentence, true).as_deref(),
            Some("Three four. ")
        );
    }

    #[test]
    fn unmatched_delimiters_resolve_to_nothing() {
        assert_eq!(
            TextObject::slice("a(bc", 2, TextObjectKind::Paren, false),
            None
        );
        assert_eq!(
            TextObject::slice("abc", 1, TextObjectKind::Paren, false),
            None
        );
    }
}
