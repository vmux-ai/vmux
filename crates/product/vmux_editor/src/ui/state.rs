use dioxus::prelude::*;
use vmux_contract::event::FileUiState;
use vmux_ui::hooks::{UiStateBinding, use_ui_selector};

#[derive(Clone, Copy)]
pub(crate) struct FileUi {
    pub(crate) binding: UiStateBinding<FileUiState>,
}

impl From<()> for FileUi {
    fn from((): ()) -> Self {
        Self {
            binding: use_context(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileUiRevision(pub(crate) Memo<u64>);

impl From<FileUi> for FileUiRevision {
    fn from(ui: FileUi) -> Self {
        Self(use_ui_selector(ui.binding, |state| {
            state.document.meta.as_ref().map_or(0, |meta| meta.revision)
        }))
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
        value: use_ui_selector(ui.binding, move |state| select(state).cloned()),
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
