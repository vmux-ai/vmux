use crate::QueryPhase;

use super::types::{InfiniteInFlight, InfinitePageDirection, InfinitePages};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagedListSnapshot<T, E = String> {
    pub items: Vec<T>,
    pub total_hint: Option<u32>,
    pub has_more: bool,
    pub has_prev: bool,
    pub loading_more: bool,
    pub loading_prev: bool,
    pub failed: bool,
    pub error: Option<E>,
    pub revision: u64,
}

impl<T, E> Default for PagedListSnapshot<T, E> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            total_hint: None,
            has_more: false,
            has_prev: false,
            loading_more: false,
            loading_prev: false,
            failed: false,
            error: None,
            revision: 0,
        }
    }
}

impl<Q, T, C, E>
    From<(
        QueryPhase,
        &InfinitePages<Q, Vec<T>, C, E>,
        Option<&InfiniteInFlight>,
    )> for PagedListSnapshot<T, E>
where
    Q: Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    fn from(
        (phase, pages, in_flight): (
            QueryPhase,
            &InfinitePages<Q, Vec<T>, C, E>,
            Option<&InfiniteInFlight>,
        ),
    ) -> Self {
        let total_items: usize = pages.pages.iter().map(Vec::len).sum();
        let mut items = Vec::with_capacity(total_items);
        for page in &pages.pages {
            items.extend(page.iter().cloned());
        }
        let (loading_more, loading_prev) = match in_flight {
            Some(active) => (
                matches!(
                    active.direction,
                    InfinitePageDirection::Initial | InfinitePageDirection::Next
                ),
                active.direction == InfinitePageDirection::Previous,
            ),
            None if matches!(phase, QueryPhase::Pending | QueryPhase::Refreshing) => (
                pages.failed_direction != Some(InfinitePageDirection::Previous),
                pages.failed_direction == Some(InfinitePageDirection::Previous),
            ),
            None => (false, false),
        };
        Self {
            items,
            total_hint: pages.total_hint,
            has_more: pages.has_next,
            has_prev: pages.has_prev,
            loading_more,
            loading_prev,
            failed: phase == QueryPhase::Error,
            error: pages.error.clone(),
            revision: pages.revision,
        }
    }
}

impl<Q, T, C, E> From<(QueryPhase, &InfinitePages<Q, Vec<T>, C, E>)> for PagedListSnapshot<T, E>
where
    Q: Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    fn from((phase, pages): (QueryPhase, &InfinitePages<Q, Vec<T>, C, E>)) -> Self {
        Self::from((phase, pages, None))
    }
}
