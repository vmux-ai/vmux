use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::Changed as ComponentChanged;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
use vmux_ecs::event::HistoryOpenIntent;
use vmux_ecs::{
    CreatedAt, LastVisitedAt, PageMetadata, UiEvent, UiIpcEventPlugin, Url, Visit, VisitCount,
    VisitedUrl,
};
use vmux_query::{InfinitePages, InfiniteQuerySubscription, PagedListSnapshot, QueryPhase};

use crate::event::{
    HistoryClearAllRequest, HistoryClearConfirmRequest, HistoryDeleteRequest, HistoryEntry,
    HistoryLoadMoreRequest, HistoryOpenRequest, HistoryQueryRequest, HistorySelectRequest,
    HistorySuggestionsRequest, HistorySuggestionsResponse,
};

use super::state::{HISTORY_PAGE_SIZE, HistoryFeed, HistoryPageState};

#[cfg(test)]
mod tests;

pub struct HistoryQueryPlugin;

impl Plugin for HistoryQueryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(
                HistoryQueryRequest,
                HistoryLoadMoreRequest,
                HistoryDeleteRequest,
                HistoryClearAllRequest,
                HistoryClearConfirmRequest,
                HistoryOpenRequest,
                HistorySelectRequest,
            )>::default(),
            UiIpcEventPlugin::<(HistorySuggestionsRequest,)>::default(),
        ))
        .add_message::<HistoryOpenIntent>()
        .add_observer(request)
        .add_observer(load_more)
        .add_observer(select_request)
        .add_observer(delete_request)
        .add_observer(clear_confirm)
        .add_observer(clear_all_request)
        .add_observer(open_request)
        .add_observer(suggestions_request)
        .add_systems(
            Update,
            broadcast_changed.after(super::spawn::HistoryWriteSet),
        )
        .add_systems(
            PostUpdate,
            publish_pages.run_if(any_with_component::<HistoryPageState>),
        );
    }
}

fn request(
    trigger: On<UiEvent<HistoryQueryRequest>>,
    mut pages: Query<(
        &mut HistoryPageState,
        &mut InfiniteQuerySubscription<HistoryFeed, Option<String>>,
        &mut InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
        &mut QueryPhase,
    )>,
) {
    let Ok((mut state, mut subscription, mut feed_pages, mut phase)) =
        pages.get_mut(trigger.event_target())
    else {
        return;
    };
    let query = trigger.event().payload.query.trim();
    state.query = if query.is_empty() {
        None
    } else {
        Some(query.to_string())
    };
    state.limit = HISTORY_PAGE_SIZE;
    state.has_more = false;
    state.loading_more = false;
    state.selected_url_bits = None;
    subscription.key = state.query.clone();
    feed_pages.pages.clear();
    feed_pages.page_cursors.clear();
    feed_pages.next_cursor = None;
    feed_pages.prev_cursor = None;
    feed_pages.has_next = false;
    feed_pages.has_prev = false;
    feed_pages.total_hint = None;
    *phase = QueryPhase::Pending;
}

fn load_more(
    trigger: On<UiEvent<HistoryLoadMoreRequest>>,
    mut pages: Query<(&mut HistoryPageState, &mut QueryPhase)>,
) {
    let Ok((mut state, mut phase)) = pages.get_mut(trigger.event_target()) else {
        return;
    };
    if !state.has_more || state.loading_more {
        return;
    }
    state.has_more = false;
    state.loading_more = true;
    state.limit = state.limit.saturating_add(HISTORY_PAGE_SIZE);
    *phase = QueryPhase::Refreshing;
}

fn select_request(
    trigger: On<UiEvent<HistorySelectRequest>>,
    mut pages: Query<&mut HistoryPageState>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event_target()) else {
        return;
    };
    state.selected_url_bits = trigger.event().payload.url_entity_bits;
}

fn clear_confirm(
    trigger: On<UiEvent<HistoryClearConfirmRequest>>,
    mut pages: Query<&mut HistoryPageState>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event_target()) else {
        return;
    };
    state.clear_confirm_open = trigger.event().payload.open;
}

#[derive(SystemParam)]
struct HistoryQuery<'w, 's> {
    urls: Query<
        'w,
        's,
        (
            Entity,
            &'static PageMetadata,
            &'static VisitCount,
            &'static LastVisitedAt,
        ),
        With<Url>,
    >,
    visits: Query<'w, 's, (Entity, &'static CreatedAt, &'static VisitedUrl), With<Visit>>,
}

impl HistoryQuery<'_, '_> {
    fn collect(&self, query: Option<&str>, limit: usize, now: i64) -> (Vec<HistoryEntry>, usize) {
        let mut ordered = Vec::new();
        if let Some(query) = query {
            let mut scored = Vec::new();
            for (entity, ..) in &self.urls {
                let score = self.score(entity, query, now);
                if score > 0.0 {
                    scored.push((score, entity));
                }
            }
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            for (_, entity) in scored {
                let Ok((_, _, _, last)) = self.urls.get(entity) else {
                    continue;
                };
                ordered.push((entity, last.0));
            }
        } else {
            for (_, created, visited) in &self.visits {
                if self.urls.contains(visited.0) {
                    ordered.push((visited.0, created.0));
                }
            }
            ordered.sort_by_key(|(_, created)| std::cmp::Reverse(*created));
        }
        let total = ordered.len();
        ordered.truncate(limit);
        let mut entries = Vec::with_capacity(ordered.len());
        for (entity, created) in ordered {
            let Ok((_, metadata, count, last)) = self.urls.get(entity) else {
                continue;
            };
            entries.push(HistoryEntry {
                url_entity_bits: entity.to_bits(),
                url: metadata.url.clone(),
                title: metadata.title.clone(),
                favicon_url: metadata.icon.favicon_url().to_string(),
                visit_created_at: created,
                visit_count: count.0,
                last_visited_at: last.0,
            });
        }
        (entries, total)
    }

    fn score(&self, entity: Entity, query: &str, now: i64) -> f32 {
        let Ok((_, metadata, count, last)) = self.urls.get(entity) else {
            return 0.0;
        };
        let strength = Self::match_strength(query, &metadata.url, &metadata.title);
        if strength == 0.0 {
            return 0.0;
        }
        let age_hours = ((now - last.0).max(0) as f32) / 3_600_000.0;
        let decay = 1.0 / (1.0 + age_hours / 24.0);
        count.0 as f32 * decay * strength
    }

    fn match_strength(query: &str, url: &str, title: &str) -> f32 {
        if query.is_empty() {
            return 1.0;
        }
        let query = query.to_lowercase();
        let url = url.to_lowercase();
        let title = title.to_lowercase();
        let mut score = 0.0;
        if url.starts_with(&query) {
            score += 3.0;
        } else if url.contains(&query) {
            score += 1.0;
        }
        if title.starts_with(&query) {
            score += 2.0;
        } else if title.contains(&query) {
            score += 1.0;
        }
        score
    }
}

fn delete_request(
    trigger: On<UiEvent<HistoryDeleteRequest>>,
    history: HistoryQuery,
    mut commands: WorldCommands,
    mut pages: Query<&mut HistoryPageState>,
) {
    if pages.get(trigger.event_target()).is_err() {
        return;
    }
    let mut target = None;
    for (entity, ..) in &history.urls {
        if entity.to_bits() == trigger.event().payload.url_entity_bits {
            target = Some(entity);
            break;
        }
    }
    let Some(target) = target else {
        return;
    };
    for (visit, _, url) in &history.visits {
        if url.0 == target {
            commands.entity(visit).despawn();
        }
    }
    commands.entity(target).despawn();
    for mut page in &mut pages {
        if page.selected_url_bits == Some(trigger.event().payload.url_entity_bits) {
            page.selected_url_bits = None;
        }
        page.set_changed();
    }
}

fn clear_all_request(
    trigger: On<UiEvent<HistoryClearAllRequest>>,
    mut commands: WorldCommands,
    urls: Query<Entity, With<Url>>,
    visits: Query<Entity, With<Visit>>,
    mut pages: Query<(Entity, &mut HistoryPageState)>,
) {
    if pages.get(trigger.event_target()).is_err() {
        return;
    }
    for e in urls.iter() {
        commands.entity(e).despawn();
    }
    for e in visits.iter() {
        commands.entity(e).despawn();
    }
    for (entity, mut page) in &mut pages {
        if entity == trigger.event_target() {
            page.clear_confirm_open = false;
        }
        page.selected_url_bits = None;
        page.set_changed();
    }
}

fn open_request(
    trigger: On<UiEvent<HistoryOpenRequest>>,
    mut messages: MessageWriter<HistoryOpenIntent>,
) {
    let req = &trigger.event().payload;
    messages.write(HistoryOpenIntent {
        url: req.url.clone(),
        in_new_stack: req.in_new_stack,
    });
}

fn broadcast_changed(
    changed_visits: Query<(), (Changed<LastVisitedAt>, With<Url>)>,
    changed_metadata: Query<(), (Changed<PageMetadata>, With<Url>)>,
    mut removed_urls: RemovedComponents<Url>,
    mut removed_visits: RemovedComponents<Visit>,
    mut pages: Query<&mut HistoryPageState>,
) {
    let urls_removed = removed_urls.read().count() > 0;
    let visits_removed = removed_visits.read().count() > 0;
    if changed_visits.iter().next().is_none()
        && changed_metadata.iter().next().is_none()
        && !urls_removed
        && !visits_removed
    {
        return;
    }
    for mut page in &mut pages {
        page.set_changed();
    }
}

fn publish_pages(
    mut pages: Query<
        (
            Entity,
            &mut HistoryPageState,
            &mut InfiniteQuerySubscription<HistoryFeed, Option<String>>,
            &mut InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
            &mut QueryPhase,
        ),
        ComponentChanged<HistoryPageState>,
    >,
    history: HistoryQuery,
    mut commands: WorldCommands,
) {
    let now = vmux_ecs::UnixMillis::now().0;
    let page_size = HISTORY_PAGE_SIZE as usize;
    for (entity, mut state, mut subscription, mut feed_pages, mut phase) in &mut pages {
        if subscription.key != state.query {
            subscription.key = state.query.clone();
        }
        let (entries, total) = history.collect(state.query.as_deref(), state.limit as usize, now);
        let has_next = total > entries.len();
        feed_pages.pages = entries
            .chunks(page_size)
            .map(<[HistoryEntry]>::to_vec)
            .collect();
        feed_pages.page_cursors = feed_pages
            .pages
            .iter()
            .enumerate()
            .map(|(idx, chunk)| {
                let start = idx * page_size;
                let end = start + chunk.len();
                let prev = (start > 0).then_some(start);
                let next = (end < total).then_some(end);
                (prev, next)
            })
            .collect();
        feed_pages.prev_cursor = None;
        feed_pages.next_cursor = has_next.then_some(entries.len());
        feed_pages.has_prev = false;
        feed_pages.has_next = has_next;
        feed_pages.total_hint = u32::try_from(total).ok();
        feed_pages.fetched_at_ms = Some(now);
        feed_pages.revision = feed_pages.revision.saturating_add(1);
        *phase = QueryPhase::Ready;

        let paged = PagedListSnapshot::from((*phase, &*feed_pages));
        let snapshot = crate::state::HistoryUiState {
            entries: paged.items,
            total_count: paged.total_hint.unwrap_or(0),
            has_more: paged.has_more,
            loading_more: paged.loading_more,
            query: state.query.clone().unwrap_or_default(),
            selected_url_bits: state.selected_url_bits,
            clear_confirm_open: state.clear_confirm_open,
        };
        let state_ref = state.bypass_change_detection();
        state_ref.has_more = paged.has_more;
        state_ref.loading_more = false;
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::HistoryUiState>::from_event(entity, &snapshot),
        );
    }
}

fn suggestions_request(
    trigger: On<UiEvent<HistorySuggestionsRequest>>,
    history: HistoryQuery,
    mut commands: WorldCommands,
) {
    let req = &trigger.event().payload;
    let (entries, _) = history.collect(
        Some(&req.query),
        req.limit as usize,
        vmux_ecs::UnixMillis::now().0,
    );
    commands.trigger(vmux_ecs::UiStateWrite::<
        vmux_api::command_bar::CommandBarUiState,
    >::from_event(
        trigger.event_target(),
        &HistorySuggestionsResponse {
            request_id: req.request_id,
            entries,
        },
    ));
}
