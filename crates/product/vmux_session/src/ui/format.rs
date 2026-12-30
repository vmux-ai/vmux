#[cfg(ui)]
pub(crate) use vmux_ui::prompt_recall::PromptHistoryDirection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResumeMenuState {
    Loading,
    Empty,
    NoMatch,
    Results,
}

impl From<(bool, bool, &str, usize)> for ResumeMenuState {
    fn from((active, loading, query, result_count): (bool, bool, &str, usize)) -> Self {
        if !active || loading {
            Self::Loading
        } else if result_count == 0 && !query.trim().is_empty() {
            Self::NoMatch
        } else if result_count == 0 {
            Self::Empty
        } else {
            Self::Results
        }
    }
}

pub(crate) struct ImportedMessages {
    pub(crate) count: u32,
    pub(crate) index: usize,
}

impl From<ImportedMessages> for bool {
    fn from(input: ImportedMessages) -> Self {
        input.count != 0 && input.index + 1 == input.count as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_menu_distinguishes_loading_from_loaded_empty() {
        assert_eq!(
            ResumeMenuState::from((false, false, "", 0)),
            ResumeMenuState::Loading
        );
        assert_eq!(
            ResumeMenuState::from((true, true, "", 0)),
            ResumeMenuState::Loading
        );
        assert_eq!(
            ResumeMenuState::from((true, false, "", 0)),
            ResumeMenuState::Empty
        );
        assert_eq!(
            ResumeMenuState::from((true, false, "missing", 0)),
            ResumeMenuState::NoMatch
        );
        assert_eq!(
            ResumeMenuState::from((true, false, "match", 1)),
            ResumeMenuState::Results
        );
    }

    #[test]
    fn handoff_divider_appears_after_last_imported_message() {
        assert!(!bool::from(ImportedMessages { count: 2, index: 0 }));
        assert!(bool::from(ImportedMessages { count: 2, index: 1 }));
        assert!(!bool::from(ImportedMessages { count: 2, index: 2 }));
        assert!(!bool::from(ImportedMessages { count: 0, index: 0 }));
    }
}
