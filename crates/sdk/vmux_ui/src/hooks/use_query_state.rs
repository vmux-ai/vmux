use dioxus::prelude::*;
use vmux_api::{UiEvent, UiState, UiStateFrame};

use crate::hooks::{send, use_ui_state};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationViewStatus {
    #[default]
    Idle,
    Pending,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MutationView<O, E = String> {
    pub status: MutationViewStatus,
    pub data: Option<O>,
    pub error: Option<E>,
}

impl<O, E> Default for MutationView<O, E> {
    fn default() -> Self {
        Self {
            status: MutationViewStatus::Idle,
            data: None,
            error: None,
        }
    }
}

impl<O, E> MutationView<O, E> {
    pub fn is_pending(&self) -> bool {
        self.status == MutationViewStatus::Pending
    }

    pub fn is_success(&self) -> bool {
        self.status == MutationViewStatus::Succeeded
    }

    pub fn is_error(&self) -> bool {
        self.status == MutationViewStatus::Failed
    }
}

pub trait QueryBinding: 'static {
    type State: UiState + rkyv::Archive + Default + 'static;
    type Key: Clone + PartialEq + 'static;
    type Data: Clone + PartialEq + 'static;
    type Error: Clone + PartialEq + 'static;
    type FetchEvent: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >;

    fn view(state: &Self::State) -> QueryView<Self::Data, Self::Error>;
    fn fetch_event(key: &Self::Key, force: bool) -> Self::FetchEvent;
}

pub struct QueryHandle<B: QueryBinding> {
    view: Memo<QueryView<B::Data, B::Error>>,
    key: Signal<B::Key>,
}

impl<B: QueryBinding> Clone for QueryHandle<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: QueryBinding> Copy for QueryHandle<B> {}

impl<B: QueryBinding> QueryHandle<B> {
    pub fn view(self) -> QueryView<B::Data, B::Error> {
        (self.view)()
    }

    pub fn data(self) -> Option<B::Data> {
        self.view.read().data.clone()
    }

    pub fn error(self) -> Option<B::Error> {
        self.view.read().error.clone()
    }

    pub fn is_loading(self) -> bool {
        self.view.read().is_loading()
    }

    pub fn is_refreshing(self) -> bool {
        self.view.read().is_refreshing()
    }

    pub fn is_ready(self) -> bool {
        self.view.read().is_ready()
    }

    pub fn is_error(self) -> bool {
        self.view.read().is_error()
    }

    pub fn refetch(self) {
        let key = self.key.read().clone();
        let _ = send(&B::fetch_event(&key, true));
    }
}

pub fn use_query<B: QueryBinding>(key: B::Key) -> QueryHandle<B>
where
    <B::State as rkyv::Archive>::Archived: rkyv::Deserialize<B::State, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    UiStateFrame<B::State, <B::State as UiState>::Update>: rkyv::Archive,
    <UiStateFrame<B::State, <B::State as UiState>::Update> as rkyv::Archive>::Archived:
        rkyv::Deserialize<
                UiStateFrame<B::State, <B::State as UiState>::Update>,
                rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
            > + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >,
{
    let binding = use_ui_state::<B::State>();
    let mut current_key = use_signal(|| key.clone());
    let mut dispatched = use_signal(|| None::<B::Key>);
    if *current_key.peek() != key {
        current_key.set(key.clone());
    }
    if dispatched.peek().as_ref() != Some(&key) {
        dispatched.set(Some(key.clone()));
        let _ = send(&B::fetch_event(&key, false));
    }
    let view = use_memo(move || {
        let snapshot = binding.state.read();
        B::view(&snapshot)
    });
    QueryHandle {
        view,
        key: current_key,
    }
}

pub trait InfiniteQueryBinding: 'static {
    type State: UiState + rkyv::Archive + Default + 'static;
    type Key: Clone + PartialEq + 'static;
    type Page: Clone + PartialEq + 'static;
    type Error: Clone + PartialEq + 'static;
    type FetchEvent: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >;
    type NextPageEvent: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >;

    fn view(state: &Self::State) -> InfiniteQueryView<Self::Page, Self::Error>;
    fn fetch_event(key: &Self::Key, force: bool) -> Self::FetchEvent;
    fn next_page_event(key: &Self::Key) -> Self::NextPageEvent;
}

pub struct InfiniteQueryHandle<B: InfiniteQueryBinding> {
    view: Memo<InfiniteQueryView<B::Page, B::Error>>,
    key: Signal<B::Key>,
}

impl<B: InfiniteQueryBinding> Clone for InfiniteQueryHandle<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: InfiniteQueryBinding> Copy for InfiniteQueryHandle<B> {}

impl<B: InfiniteQueryBinding> InfiniteQueryHandle<B> {
    pub fn view(self) -> InfiniteQueryView<B::Page, B::Error> {
        (self.view)()
    }

    pub fn pages(self) -> Vec<B::Page> {
        self.view.read().pages.clone()
    }

    pub fn has_next(self) -> bool {
        self.view.read().has_next
    }

    pub fn is_loading(self) -> bool {
        self.view.read().is_loading()
    }

    pub fn is_loading_more(self) -> bool {
        self.view.read().is_loading_more()
    }

    pub fn refetch(self) {
        let key = self.key.read().clone();
        let _ = send(&B::fetch_event(&key, true));
    }

    pub fn fetch_next(self) {
        let key = self.key.read().clone();
        let _ = send(&B::next_page_event(&key));
    }
}

pub fn use_infinite_query<B: InfiniteQueryBinding>(key: B::Key) -> InfiniteQueryHandle<B>
where
    <B::State as rkyv::Archive>::Archived: rkyv::Deserialize<B::State, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    UiStateFrame<B::State, <B::State as UiState>::Update>: rkyv::Archive,
    <UiStateFrame<B::State, <B::State as UiState>::Update> as rkyv::Archive>::Archived:
        rkyv::Deserialize<
                UiStateFrame<B::State, <B::State as UiState>::Update>,
                rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
            > + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >,
{
    let binding = use_ui_state::<B::State>();
    let mut current_key = use_signal(|| key.clone());
    let mut dispatched = use_signal(|| None::<B::Key>);
    if *current_key.peek() != key {
        current_key.set(key.clone());
    }
    if dispatched.peek().as_ref() != Some(&key) {
        dispatched.set(Some(key.clone()));
        let _ = send(&B::fetch_event(&key, false));
    }
    let view = use_memo(move || {
        let snapshot = binding.state.read();
        B::view(&snapshot)
    });
    InfiniteQueryHandle {
        view,
        key: current_key,
    }
}

pub trait MutationBinding: 'static {
    type State: UiState + rkyv::Archive + Default + 'static;
    type Input: 'static;
    type Output: Clone + PartialEq + 'static;
    type Error: Clone + PartialEq + 'static;
    type TriggerEvent: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >;

    fn view(state: &Self::State) -> MutationView<Self::Output, Self::Error>;
    fn trigger_event(input: Self::Input) -> Self::TriggerEvent;
}

pub struct MutationHandle<B: MutationBinding> {
    view: Memo<MutationView<B::Output, B::Error>>,
}

impl<B: MutationBinding> Clone for MutationHandle<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: MutationBinding> Copy for MutationHandle<B> {}

impl<B: MutationBinding> MutationHandle<B> {
    pub fn mutate(self, input: B::Input) {
        let _ = send(&B::trigger_event(input));
    }

    pub fn view(self) -> MutationView<B::Output, B::Error> {
        (self.view)()
    }

    pub fn is_pending(self) -> bool {
        self.view.read().is_pending()
    }

    pub fn is_success(self) -> bool {
        self.view.read().is_success()
    }

    pub fn is_error(self) -> bool {
        self.view.read().is_error()
    }
}

pub fn use_mutation<B: MutationBinding>() -> MutationHandle<B>
where
    <B::State as rkyv::Archive>::Archived: rkyv::Deserialize<B::State, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>
        + for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>,
    UiStateFrame<B::State, <B::State as UiState>::Update>: rkyv::Archive,
    <UiStateFrame<B::State, <B::State as UiState>::Update> as rkyv::Archive>::Archived:
        rkyv::Deserialize<
                UiStateFrame<B::State, <B::State as UiState>::Update>,
                rkyv::api::high::HighDeserializer<rkyv::rancor::Error>,
            > + for<'a> rkyv::bytecheck::CheckBytes<
                rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>,
            >,
{
    let binding = use_ui_state::<B::State>();
    let view = use_memo(move || {
        let snapshot = binding.state.read();
        B::view(&snapshot)
    });
    MutationHandle { view }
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
    fn query_and_mutation_views_distinguish_loading_swr_and_terminal_states() {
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

        let mut_view = MutationView::<String> {
            status: MutationViewStatus::Pending,
            data: None,
            error: None,
        };
        assert!(mut_view.is_pending());
        assert!(!mut_view.is_success());
        assert!(!mut_view.is_error());
    }
}
