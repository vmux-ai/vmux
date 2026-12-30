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

impl PromptHistoryDirection {
    pub fn move_in(
        self,
        history: &[String],
        cursor: Option<usize>,
        scratch: &str,
        current: &str,
    ) -> (String, Option<usize>, String) {
        if history.is_empty() {
            return (current.to_string(), cursor, scratch.to_string());
        }
        let clamped = cursor.map(|index| index.min(history.len().saturating_sub(1)));
        match self {
            Self::Older => {
                let next = clamped.map_or(history.len() - 1, |index| index.saturating_sub(1));
                let scratch = if clamped.is_none() { current } else { scratch };
                (history[next].clone(), Some(next), scratch.to_string())
            }
            Self::Newer => match clamped {
                Some(index) if index + 1 < history.len() => (
                    history[index + 1].clone(),
                    Some(index + 1),
                    scratch.to_string(),
                ),
                Some(_) => (scratch.to_string(), None, scratch.to_string()),
                None => (current.to_string(), None, scratch.to_string()),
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
        let (value, cursor, scratch) =
            PromptHistoryDirection::Older.move_in(&history, None, "", "unfinished");
        assert_eq!(
            (value.as_str(), cursor, scratch.as_str()),
            ("second", Some(1), "unfinished")
        );

        let (value, cursor, scratch) =
            PromptHistoryDirection::Older.move_in(&history, cursor, &scratch, &value);
        assert_eq!((value.as_str(), cursor), ("first", Some(0)));

        let (value, cursor, scratch) =
            PromptHistoryDirection::Newer.move_in(&history, cursor, &scratch, &value);
        assert_eq!((value.as_str(), cursor), ("second", Some(1)));

        let (value, cursor, _) =
            PromptHistoryDirection::Newer.move_in(&history, cursor, &scratch, &value);
        assert_eq!(
            (value.as_str(), cursor),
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
        let (_, cursor, scratch) =
            PromptHistoryDirection::Older.move_in(&full, None, "", "unfinished");
        assert_eq!(cursor, Some(3));

        let shorter = vec!["first".to_string(), "second".to_string()];
        let (value, clamped, kept) =
            PromptHistoryDirection::Older.move_in(&shorter, cursor, &scratch, "fourth");
        assert_eq!(
            (value.as_str(), clamped, kept.as_str()),
            ("first", Some(0), "unfinished")
        );

        let single = vec!["first".to_string()];
        let (value, clamped, kept) =
            PromptHistoryDirection::Older.move_in(&single, cursor, &scratch, "fourth");
        assert_eq!(
            (value.as_str(), clamped, kept.as_str()),
            ("first", Some(0), "unfinished")
        );

        let (value, restored, kept) =
            PromptHistoryDirection::Newer.move_in(&shorter, cursor, &scratch, "fourth");
        assert_eq!(
            (value.as_str(), restored, kept.as_str()),
            ("unfinished", None, "unfinished")
        );
    }
}
