use similar::{ChangeTag, TextDiff};

use crate::line::ChangeKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordSpan {
    pub kind: ChangeKind,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordDiff {
    pub spans: Vec<WordSpan>,
}

impl From<(&str, &str)> for WordDiff {
    fn from((old, new): (&str, &str)) -> Self {
        let mut spans: Vec<WordSpan> = Vec::new();
        for change in TextDiff::from_words(old, new).iter_all_changes() {
            let kind = ChangeKind::from(change.tag());
            let value = change.value();
            if let Some(last) = spans.last_mut()
                && last.kind == kind
            {
                last.text.push_str(value);
            } else {
                spans.push(WordSpan {
                    kind,
                    text: value.to_string(),
                });
            }
        }
        Self { spans }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    pub text: String,
    pub emphasized: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineDiff {
    pub old_spans: Vec<InlineSpan>,
    pub new_spans: Vec<InlineSpan>,
}

impl From<(&str, &str)> for InlineDiff {
    fn from((old_line, new_line): (&str, &str)) -> Self {
        let mut old_spans: Vec<InlineSpan> = Vec::new();
        let mut new_spans: Vec<InlineSpan> = Vec::new();
        let push_span = |spans: &mut Vec<InlineSpan>, text: &str, emphasized: bool| {
            if text.is_empty() {
                return;
            }
            if let Some(last) = spans.last_mut()
                && last.emphasized == emphasized
            {
                last.text.push_str(text);
            } else {
                spans.push(InlineSpan {
                    text: text.to_string(),
                    emphasized,
                });
            }
        };
        for change in TextDiff::from_words(old_line, new_line).iter_all_changes() {
            let value = change.value();
            match change.tag() {
                ChangeTag::Equal => {
                    push_span(&mut old_spans, value, false);
                    push_span(&mut new_spans, value, false);
                }
                ChangeTag::Delete => {
                    push_span(&mut old_spans, value, true);
                }
                ChangeTag::Insert => {
                    push_span(&mut new_spans, value, true);
                }
            }
        }
        Self {
            old_spans,
            new_spans,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_changed_words_and_merges_adjacent_runs() {
        let diff = WordDiff::from(("let count = 1;", "let total = 2;"));
        assert!(
            diff.spans
                .iter()
                .any(|span| span.kind == ChangeKind::Delete && span.text == "count")
        );
        assert!(
            diff.spans
                .iter()
                .any(|span| span.kind == ChangeKind::Insert && span.text == "total")
        );
        let reconstructed_old: String = diff
            .spans
            .iter()
            .filter(|span| span.kind != ChangeKind::Insert)
            .map(|span| span.text.as_str())
            .collect();
        let reconstructed_new: String = diff
            .spans
            .iter()
            .filter(|span| span.kind != ChangeKind::Delete)
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(reconstructed_old, "let count = 1;");
        assert_eq!(reconstructed_new, "let total = 2;");
    }

    #[test]
    fn inline_diff_marks_only_changed_tokens_as_emphasized() {
        let inline = InlineDiff::from(("status: Applied", "status: Interview"));
        assert_eq!(
            inline.old_spans,
            vec![
                InlineSpan {
                    text: "status: ".to_string(),
                    emphasized: false,
                },
                InlineSpan {
                    text: "Applied".to_string(),
                    emphasized: true,
                },
            ]
        );
        assert_eq!(
            inline.new_spans,
            vec![
                InlineSpan {
                    text: "status: ".to_string(),
                    emphasized: false,
                },
                InlineSpan {
                    text: "Interview".to_string(),
                    emphasized: true,
                },
            ]
        );
    }
}
