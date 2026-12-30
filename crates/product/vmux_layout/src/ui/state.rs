use dioxus::prelude::*;
use std::collections::HashMap;
use vmux_ui::hooks::{OptimisticMap, UiStateBinding, use_optimistic_map, use_ui_state};

use crate::state::LayoutUiState;

#[derive(Clone, Copy)]
pub(crate) struct LayoutUi {
    pub(crate) binding: UiStateBinding<LayoutUiState>,
    pub(crate) selected_stacks: OptimisticMap<u64, Option<u64>>,
}

impl LayoutUi {
    pub(crate) fn use_state() -> Self {
        let root = use_ui_state::<LayoutUiState>();
        let mut observed = HashMap::new();
        if let Some(sheet) = &root.state.read().side_sheet {
            for pane in &sheet.panes {
                let active = pane
                    .stacks
                    .iter()
                    .find(|stack| stack.is_active)
                    .map(|stack| stack.id);
                observed.insert(pane.id, active);
            }
        }
        Self {
            binding: root,
            selected_stacks: use_optimistic_map(observed),
        }
    }

    pub(crate) fn provide(self) {
        use_context_provider(|| self);
    }

    pub(crate) fn current() -> Self {
        use_context::<Self>()
    }

    pub(crate) fn use_selector<S>(self, select: impl Fn(&LayoutUiState) -> S + 'static) -> Memo<S>
    where
        S: Clone + PartialEq + 'static,
    {
        self.binding.use_selector(select)
    }
}
