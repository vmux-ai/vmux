use dioxus::prelude::*;
use vmux_api::{UiState, UiStateFrame};

use crate::hooks::use_ui_state;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueryViewStatus {
    #[default]
    Idle,
    Pending,
    Refreshing,
    Ready,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryView<T, E = String> {
    pub status: QueryViewStatus,
    pub data: Option<T>,
    pub error: Option<E>,
    pub revision: u64,
}

impl<T, E> Default for QueryView<T, E> {
    fn default() -> Self {
        Self {
            status: QueryViewStatus::Idle,
            data: None,
            error: None,
            revision: 0,
        }
    }
}

impl<T, E> QueryView<T, E> {
    pub fn is_loading(&self) -> bool {
        self.status == QueryViewStatus::Pending && self.data.is_none()
    }

    pub fn is_refreshing(&self) -> bool {
        self.status == QueryViewStatus::Refreshing
    }

    pub fn is_ready(&self) -> bool {
        self.status == QueryViewStatus::Ready
    }

    pub fn is_error(&self) -> bool {
        self.status == QueryViewStatus::Error
    }

    pub fn has_data(&self) -> bool {
        self.data.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfiniteQueryView<P, E = String> {
    pub status: QueryViewStatus,
    pub pages: Vec<P>,
    pub has_next: bool,
    pub has_prev: bool,
    pub error: Option<E>,
    pub revision: u64,
}

impl<P, E> Default for InfiniteQueryView<P, E> {
    fn default() -> Self {
        Self {
            status: QueryViewStatus::Idle,
            pages: Vec::new(),
            has_next: false,
            has_prev: false,
            error: None,
            revision: 0,
        }
    }
}

impl<P, E> InfiniteQueryView<P, E> {
    pub fn is_loading(&self) -> bool {
        self.status == QueryViewStatus::Pending && self.pages.is_empty()
    }

    pub fn is_loading_more(&self) -> bool {
        self.status == QueryViewStatus::Refreshing && !self.pages.is_empty()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
}

pub fn use_query_view<S, T, E>(
    project: impl Fn(&S) -> QueryView<T, E> + 'static,
) -> Memo<QueryView<T, E>>
where
    S: UiState + rkyv::Archive + Default + 'static,
    S::Archived: rkyv::Deserialize<S, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    UiStateFrame<S, S::Update>: rkyv::Archive,
    <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<
            UiStateFrame<S, S::Update>,
            rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
        > + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    T: Clone + PartialEq + 'static,
    E: Clone + PartialEq + 'static,
{
    let binding = use_ui_state::<S>();
    use_memo(move || {
        let snapshot = binding.state.read();
        project(&snapshot)
    })
}

pub fn use_infinite_query_view<S, P, E>(
    project: impl Fn(&S) -> InfiniteQueryView<P, E> + 'static,
) -> Memo<InfiniteQueryView<P, E>>
where
    S: UiState + rkyv::Archive + Default + 'static,
    S::Archived: rkyv::Deserialize<S, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    UiStateFrame<S, S::Update>: rkyv::Archive,
    <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<
            UiStateFrame<S, S::Update>,
            rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
        > + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    P: Clone + PartialEq + 'static,
    E: Clone + PartialEq + 'static,
{
    let binding = use_ui_state::<S>();
    use_memo(move || {
        let snapshot = binding.state.read();
        project(&snapshot)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_view_helpers_distinguish_initial_loading_from_swr_refresh() {
        let pending = QueryView::<String> {
            status: QueryViewStatus::Pending,
            data: None,
            error: None,
            revision: 0,
        };
        assert!(pending.is_loading());
        assert!(!pending.is_refreshing());
        assert!(!pending.has_data());

        let refreshing = QueryView::<String> {
            status: QueryViewStatus::Refreshing,
            data: Some("cached".into()),
            error: None,
            revision: 1,
        };
        assert!(!refreshing.is_loading());
        assert!(refreshing.is_refreshing());
        assert!(refreshing.has_data());

        let infinite = InfiniteQueryView::<Vec<u32>> {
            status: QueryViewStatus::Refreshing,
            pages: vec![vec![1, 2]],
            has_next: true,
            has_prev: false,
            error: None,
            revision: 1,
        };
        assert!(!infinite.is_loading());
        assert!(infinite.is_loading_more());
        assert_eq!(infinite.page_count(), 1);
    }
}
