#[cfg(ui)]
pub(crate) use vmux_ui::prompt_recall::PromptHistoryDirection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResumeMenuState {
    Loading,
    Empty,
    NoMatch,
    Results,
}

impl ResumeMenuState {
    pub(crate) fn resolve(active: bool, loading: bool, query: &str, result_count: usize) -> Self {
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

pub(crate) struct ImportedMessages(u32);

impl ImportedMessages {
    pub(crate) fn new(count: u32) -> Self {
        Self(count)
    }

    pub(crate) fn boundary(&self, message_index: usize) -> bool {
        self.0 != 0 && message_index + 1 == self.0 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_menu_distinguishes_loading_from_loaded_empty() {
        assert_eq!(
            ResumeMenuState::resolve(false, false, "", 0),
            ResumeMenuState::Loading
        );
        assert_eq!(
            ResumeMenuState::resolve(true, true, "", 0),
            ResumeMenuState::Loading
        );
        assert_eq!(
            ResumeMenuState::resolve(true, false, "", 0),
            ResumeMenuState::Empty
        );
        assert_eq!(
            ResumeMenuState::resolve(true, false, "missing", 0),
            ResumeMenuState::NoMatch
        );
        assert_eq!(
            ResumeMenuState::resolve(true, false, "match", 1),
            ResumeMenuState::Results
        );
    }

    #[test]
    fn handoff_divider_appears_after_last_imported_message() {
        let imported = ImportedMessages::new(2);
        assert!(!imported.boundary(0));
        assert!(imported.boundary(1));
        assert!(!imported.boundary(2));
        assert!(!ImportedMessages::new(0).boundary(0));
    }
}
