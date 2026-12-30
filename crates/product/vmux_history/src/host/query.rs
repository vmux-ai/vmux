use std::cmp::{Ordering, Reverse};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::Changed as ComponentChanged;
use bevy_ecs::system::Commands as WorldCommands;
use vmux_api::command_bar::CommandBarUiState;
use vmux_contract::event::HistoryOpenIntent;
use vmux_contract::{Url, Visit, VisitCount, VisitedUrl};
use vmux_ecs::{CreatedAt, LastVisitedAt, PageMetadata, UiEvent, UiIpcEventPlugin};
use vmux_query::{InfinitePages, InfiniteQuerySubscription, PagedListSnapshot, Phase};

use crate::event::{
    HistoryClearAllRequest, HistoryClearConfirmRequest, HistoryDeleteRequest, HistoryEntry,
    HistoryLoadMoreRequest, HistoryOpenRequest, HistoryQueryRequest, HistorySelectRequest,
    HistorySuggestionsRequest, HistorySuggestionsResponse,
};

use super::state::{HISTORY_PAGE_SIZE, HistoryFeed, HistoryPageState};
use crate::state::HistoryUiState;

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
            broadcast_changed
                .after(super::spawn::HistoryWriteSet)
                .run_if(any_with_component::<HistoryPageState>),
        )
        .add_systems(
            PostUpdate,
            (populate_pages, emit_pages)
                .chain()
                .run_if(any_with_component::<HistoryPageState>),
        );
    }
}

fn request(
    trigger: On<UiEvent<HistoryQueryRequest>>,
    mut pages: Query<(
        &mut HistoryPageState,
        &mut InfiniteQuerySubscription<HistoryFeed, Option<String>>,
        &mut InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
        &mut Phase,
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
    *phase = Phase::Pending;
}

fn load_more(
    trigger: On<UiEvent<HistoryLoadMoreRequest>>,
    mut pages: Query<(&mut HistoryPageState, &mut Phase)>,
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
    *phase = Phase::Refreshing;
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

fn delete_request(
    trigger: On<UiEvent<HistoryDeleteRequest>>,
    urls: Query<Entity, With<Url>>,
    visits: Query<(Entity, &VisitedUrl), With<Visit>>,
    mut commands: WorldCommands,
    mut pages: Query<&mut HistoryPageState>,
) {
    if pages.get(trigger.event_target()).is_err() {
        return;
    }
    let Some(target) = urls
        .iter()
        .find(|entity| entity.to_bits() == trigger.event().payload.url_entity_bits)
    else {
        return;
    };
    for (visit, url) in &visits {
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

fn populate_pages(
    mut pages: Populated<
        (
            &HistoryPageState,
            &mut InfiniteQuerySubscription<HistoryFeed, Option<String>>,
            &mut InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
            &mut Phase,
        ),
        ComponentChanged<HistoryPageState>,
    >,
    urls: Query<(Entity, &PageMetadata, &VisitCount, &LastVisitedAt), With<Url>>,
    visits: Query<(&CreatedAt, &VisitedUrl), With<Visit>>,
) {
    let now = vmux_ecs::UnixMillis::now().0;
    let page_size = HISTORY_PAGE_SIZE as usize;
    for (state, mut subscription, mut feed_pages, mut phase) in &mut pages {
        subscription.key.clone_from(&state.query);
        let mut ordered = Vec::new();
        if let Some(query) = state.query.as_deref() {
            let q = query.to_lowercase();
            let mut scored = Vec::new();
            for (url_entity, metadata, count, last) in &urls {
                let strength = if q.is_empty() {
                    1.0
                } else {
                    let (u, t) = (metadata.url.to_lowercase(), metadata.title.to_lowercase());
                    f32::from(u.contains(&q))
                        + 2.0 * f32::from(u.starts_with(&q))
                        + f32::from(t.contains(&q))
                        + f32::from(t.starts_with(&q))
                };
                if strength > 0.0 {
                    let age_hours = ((now - last.0).max(0) as f32) / 3_600_000.0;
                    let score = count.0 as f32 * (1.0 / (1.0 + age_hours / 24.0)) * strength;
                    scored.push((score, url_entity, last.0));
                }
            }
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
            ordered.extend(scored.into_iter().map(|(_, entity, last)| (entity, last)));
        } else {
            for (created, visited) in &visits {
                if urls.contains(visited.0) {
                    ordered.push((visited.0, created.0));
                }
            }
            ordered.sort_by_key(|(_, created)| Reverse(*created));
        }
        let total = ordered.len();
        ordered.truncate(state.limit as usize);
        let mut entries = Vec::with_capacity(ordered.len());
        for (url_entity, created) in ordered {
            let Ok((_, metadata, count, last)) = urls.get(url_entity) else {
                continue;
            };
            entries.push(HistoryEntry {
                url_entity_bits: url_entity.to_bits(),
                url: metadata.url.clone(),
                title: metadata.title.clone(),
                favicon_url: metadata.icon.as_ref().to_string(),
                visit_created_at: created,
                visit_count: count.0,
                last_visited_at: last.0,
            });
        }
        let has_next = total > entries.len();
        feed_pages.pages = entries
            .chunks(page_size)
            .map(<[HistoryEntry]>::to_vec)
            .collect();
        feed_pages.page_cursors = (0..feed_pages.pages.len())
            .map(|idx| {
                let start = idx * page_size;
                let end = (start + page_size).min(entries.len());
                ((start > 0).then_some(start), (end < total).then_some(end))
            })
            .collect();
        feed_pages.prev_cursor = None;
        feed_pages.next_cursor = has_next.then_some(entries.len());
        feed_pages.has_prev = false;
        feed_pages.has_next = has_next;
        feed_pages.total_hint = u32::try_from(total).ok();
        feed_pages.fetched_at_ms = Some(now);
        feed_pages.revision = feed_pages.revision.saturating_add(1);
        *phase = Phase::Ready;
    }
}

fn emit_pages(
    mut pages: Populated<
        (
            Entity,
            &mut HistoryPageState,
            &InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
            &Phase,
        ),
        ComponentChanged<HistoryPageState>,
    >,
    mut commands: WorldCommands,
) {
    for (entity, mut state, feed_pages, phase) in &mut pages {
        let paged = PagedListSnapshot::from((*phase, feed_pages));
        let snapshot = HistoryUiState {
            entries: paged.items,
            total_count: paged.total_hint.unwrap_or(0),
            has_more: paged.has_more,
            loading_more: paged.loading_more,
            query: state.query.clone().unwrap_or_default(),
            selected_url_bits: state.selected_url_bits,
            clear_confirm_open: state.clear_confirm_open,
        };
        let state_ref = state.bypass_change_detection();
        (state_ref.has_more, state_ref.loading_more) = (paged.has_more, false);
        commands.trigger(vmux_ecs::UiStateWrite::<HistoryUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

fn suggestions_request(
    trigger: On<UiEvent<HistorySuggestionsRequest>>,
    urls: Query<(Entity, &PageMetadata, &VisitCount, &LastVisitedAt), With<Url>>,
    mut commands: WorldCommands,
) {
    let req = &trigger.event().payload;
    let now = vmux_ecs::UnixMillis::now().0;
    let query_lower = req.query.to_lowercase();
    let mut scored = Vec::new();
    for (url_entity, metadata, count, last) in &urls {
        let strength = if query_lower.is_empty() {
            1.0
        } else {
            let url_lower = metadata.url.to_lowercase();
            let title_lower = metadata.title.to_lowercase();
            let u = if url_lower.starts_with(&query_lower) {
                3.0
            } else if url_lower.contains(&query_lower) {
                1.0
            } else {
                0.0
            };
            let t = if title_lower.starts_with(&query_lower) {
                2.0
            } else if title_lower.contains(&query_lower) {
                1.0
            } else {
                0.0
            };
            u + t
        };
        if strength > 0.0 {
            let age_hours = ((now - last.0).max(0) as f32) / 3_600_000.0;
            let score = count.0 as f32 * (1.0 / (1.0 + age_hours / 24.0)) * strength;
            scored.push((score, url_entity, last.0));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    scored.truncate(req.limit as usize);
    let mut entries = Vec::with_capacity(scored.len());
    for (_, url_entity, created) in scored {
        let Ok((_, metadata, count, last)) = urls.get(url_entity) else {
            continue;
        };
        entries.push(HistoryEntry {
            url_entity_bits: url_entity.to_bits(),
            url: metadata.url.clone(),
            title: metadata.title.clone(),
            favicon_url: metadata.icon.as_ref().to_string(),
            visit_created_at: created,
            visit_count: count.0,
            last_visited_at: last.0,
        });
    }
    commands.trigger(vmux_ecs::UiStateWrite::<CommandBarUiState>::from_event(
        trigger.event_target(),
        &HistorySuggestionsResponse {
            request_id: req.request_id,
            entries,
        },
    ));
}
