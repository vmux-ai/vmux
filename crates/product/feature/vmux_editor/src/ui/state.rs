use dioxus::prelude::*;
use vmux_contract::event::FileUiState;
use vmux_ui::hooks::{UiStateBinding, use_ui_state};

#[derive(Clone, Copy)]
pub(crate) struct FileUi {
    binding: UiStateBinding<FileUiState>,
}

impl FileUi {
    pub(crate) fn use_root() -> Self {
        Self {
            binding: use_ui_state::<FileUiState>(),
        }
    }

    pub(crate) fn current() -> Self {
        Self {
            binding: UiStateBinding::use_context(),
        }
    }

    pub(crate) fn use_revision(self) -> Memo<u64> {
        self.binding
            .use_selector(|state| state.document.meta.as_ref().map_or(0, |meta| meta.revision))
    }

    pub(crate) fn use_value<T>(self, select: fn(&FileUiState) -> Option<&T>) -> Memo<Option<T>>
    where
        T: Clone + PartialEq + 'static,
    {
        self.binding
            .use_selector(move |state| select(state).cloned())
    }
}

pub(crate) fn use_file_ui_field<T>(
    ui: FileUi,
    select: fn(&FileUiState) -> Option<&T>,
) -> FileUiField<T>
where
    T: Clone + PartialEq + 'static,
{
    FileUiField {
        value: ui.use_value(select),
        handled: use_signal(|| None),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileUiField<T: 'static> {
    value: Memo<Option<T>>,
    handled: Signal<Option<T>>,
}

impl<T> Iterator for FileUiField<T>
where
    T: Clone + PartialEq + 'static,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.value.read().clone();
        if value == *self.handled.peek() {
            return None;
        }
        self.handled.set(value.clone());
        value
    }
}
