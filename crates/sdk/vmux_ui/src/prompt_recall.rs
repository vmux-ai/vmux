#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptHistoryDirection {
    Older,
    Newer,
}

impl TryFrom<(&str, bool, &str, usize, usize)> for PromptHistoryDirection {
    type Error = ();

    fn try_from(
        (key, ctrl, value, selection_start, selection_end): (&str, bool, &str, usize, usize),
    ) -> Result<Self, Self::Error> {
        if selection_start != selection_end {
            return Err(());
        }
        if ctrl {
            return match key {
                "n" | "N" => Ok(Self::Newer),
                "p" | "P" => Ok(Self::Older),
                _ => Err(()),
            };
        }
        let caret = value.floor_char_boundary(selection_start.min(value.len()));
        let (before, after) = value.split_at_checked(caret).ok_or(())?;
        match key {
            "ArrowUp" if !before.contains('\n') => Ok(Self::Older),
            "ArrowDown" if !after.contains('\n') => Ok(Self::Newer),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PromptRecall<'a> {
    pub direction: PromptHistoryDirection,
    pub history: &'a [String],
    pub cursor: Option<usize>,
    pub scratch: &'a str,
    pub current: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptRecallOutcome {
    pub draft: String,
    pub cursor: Option<usize>,
    pub scratch: String,
}

impl From<PromptRecall<'_>> for PromptRecallOutcome {
    fn from(input: PromptRecall<'_>) -> Self {
        if input.history.is_empty() {
            return Self {
                draft: input.current.to_string(),
                cursor: input.cursor,
                scratch: input.scratch.to_string(),
            };
        }
        let clamped = input
            .cursor
            .map(|index| index.min(input.history.len().saturating_sub(1)));
        match input.direction {
            PromptHistoryDirection::Older => {
                let next = clamped.map_or(input.history.len() - 1, |index| index.saturating_sub(1));
                let scratch = if clamped.is_none() {
                    input.current
                } else {
                    input.scratch
                };
                Self {
                    draft: input.history[next].clone(),
                    cursor: Some(next),
                    scratch: scratch.to_string(),
                }
            }
            PromptHistoryDirection::Newer => match clamped {
                Some(index) if index + 1 < input.history.len() => Self {
                    draft: input.history[index + 1].clone(),
                    cursor: Some(index + 1),
                    scratch: input.scratch.to_string(),
                },
                Some(_) => Self {
                    draft: input.scratch.to_string(),
                    cursor: None,
                    scratch: input.scratch.to_string(),
                },
                None => Self {
                    draft: input.current.to_string(),
                    cursor: None,
                    scratch: input.scratch.to_string(),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_history_uses_arrows_at_text_boundaries_and_ctrl_np_anywhere() {
        assert_eq!(
            PromptHistoryDirection::try_from(("ArrowUp", false, "first\nsecond", 2, 2)).ok(),
            Some(PromptHistoryDirection::Older)
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("ArrowUp", false, "first\nsecond", 8, 8)).ok(),
            None
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("ArrowDown", false, "first\nsecond", 8, 8)).ok(),
            Some(PromptHistoryDirection::Newer)
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("p", true, "first\nsecond", 8, 8)).ok(),
            Some(PromptHistoryDirection::Older)
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("n", true, "first\nsecond", 2, 4)).ok(),
            None
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("ArrowUp", false, "日本語", 1, 1)).ok(),
            Some(PromptHistoryDirection::Older)
        );
        assert_eq!(
            PromptHistoryDirection::try_from(("ArrowDown", false, "日本語", 1, 1)).ok(),
            Some(PromptHistoryDirection::Newer)
        );
    }

    #[test]
    fn prompt_history_restores_unsent_scratch_after_newest_entry() {
        let history = vec!["first".to_string(), "second".to_string()];
        let first = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Older,
            history: &history,
            cursor: None,
            scratch: "",
            current: "unfinished",
        });
        assert_eq!(
            (first.draft.as_str(), first.cursor, first.scratch.as_str()),
            ("second", Some(1), "unfinished")
        );

        let second = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Older,
            history: &history,
            cursor: first.cursor,
            scratch: &first.scratch,
            current: &first.draft,
        });
        assert_eq!((second.draft.as_str(), second.cursor), ("first", Some(0)));

        let third = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Newer,
            history: &history,
            cursor: second.cursor,
            scratch: &second.scratch,
            current: &second.draft,
        });
        assert_eq!((third.draft.as_str(), third.cursor), ("second", Some(1)));

        let fourth = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Newer,
            history: &history,
            cursor: third.cursor,
            scratch: &third.scratch,
            current: &third.draft,
        });
        assert_eq!(
            (fourth.draft.as_str(), fourth.cursor),
            ("unfinished", None),
            "walking back past the newest entry has to return what the reader had typed"
        );
    }

    #[test]
    fn prompt_history_clamps_stale_cursor_when_history_shrinks() {
        let full = vec![
            "first".to_string(),
            "second".to_string(),
            "third".to_string(),
            "fourth".to_string(),
        ];
        let initial = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Older,
            history: &full,
            cursor: None,
            scratch: "",
            current: "unfinished",
        });
        assert_eq!(initial.cursor, Some(3));

        let shorter = vec!["first".to_string(), "second".to_string()];
        let clamped = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Older,
            history: &shorter,
            cursor: initial.cursor,
            scratch: &initial.scratch,
            current: "fourth",
        });
        assert_eq!(
            (
                clamped.draft.as_str(),
                clamped.cursor,
                clamped.scratch.as_str()
            ),
            ("first", Some(0), "unfinished")
        );

        let single = vec!["first".to_string()];
        let clamped = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Older,
            history: &single,
            cursor: initial.cursor,
            scratch: &initial.scratch,
            current: "fourth",
        });
        assert_eq!(
            (
                clamped.draft.as_str(),
                clamped.cursor,
                clamped.scratch.as_str()
            ),
            ("first", Some(0), "unfinished")
        );

        let restored = PromptRecallOutcome::from(PromptRecall {
            direction: PromptHistoryDirection::Newer,
            history: &shorter,
            cursor: initial.cursor,
            scratch: &initial.scratch,
            current: "fourth",
        });
        assert_eq!(
            (
                restored.draft.as_str(),
                restored.cursor,
                restored.scratch.as_str()
            ),
            ("unfinished", None, "unfinished")
        );
    }
}
