use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{
    ExplorerDocument, ExplorerFindInFilesRequest, ExplorerGoto, ExplorerGotoLineRequest,
    ExplorerSearchCompleted, ExplorerSearchEvent,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{Dirty, UiEvent};

use super::{ExplorerSearchQuery, ExplorerSearchResults, GlobalSearchRequest, PendingGlobalSearch};
use crate::host::explorer::panel::StackExplorerVisibility;
use crate::host::explorer::{ExplorerPanelDefaults, ExplorerPanelSent};

pub(super) struct ExecutionPlugin;

impl Plugin for ExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (queue, apply, emit).chain())
            .add_observer(goto)
            .add_observer(adopt_completed);
    }
}

fn goto(
    trigger: On<UiEvent<ExplorerGoto>>,
    views: Query<&ExplorerDocument>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(file_view) = views.get(entity) else {
        return;
    };
    commands.trigger(ExplorerGotoLineRequest {
        entity,
        path: file_view.path.clone(),
        line: trigger.event().payload.line,
    });
}

fn queue(mut reader: PopulatedMessageReader<GlobalSearchRequest>, mut commands: Commands) {
    for request in reader.read() {
        commands.spawn(PendingGlobalSearch::from(request.clone()));
    }
}

fn apply(
    mut pending: Populated<(Entity, &mut PendingGlobalSearch)>,
    views: Query<(Entity, &ExplorerDocument, Option<&ChildOf>)>,
    mut queries: Query<&mut ExplorerSearchQuery>,
    visibility: Query<&StackExplorerVisibility>,
    panel: Single<&ExplorerPanelDefaults>,
    mut commands: Commands,
) {
    for (pending_entity, mut pending_request) in &mut pending {
        let request = &pending_request.request;
        let Some((entity, _, parent)) = views
            .iter()
            .find(|(_, view, _)| view.path == request.target_path)
        else {
            pending_request.retries_left = pending_request.retries_left.saturating_sub(1);
            if pending_request.retries_left == 0 {
                commands.entity(pending_entity).despawn();
            }
            continue;
        };
        let scope = parent.map(ChildOf::parent).unwrap_or(entity);
        let explorer_visible = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(panel.default_visible);
        if !explorer_visible {
            commands
                .entity(scope)
                .insert(StackExplorerVisibility { visible: true });
            for (view, _, parent) in &views {
                let view_scope = parent.map(ChildOf::parent).unwrap_or(view);
                if view_scope == scope {
                    commands.entity(view).remove::<ExplorerPanelSent>();
                }
            }
        }
        commands.trigger(ExplorerFindInFilesRequest { entity });
        let request = pending_request.request.clone();
        let generation = if let Ok(mut query) = queries.get_mut(entity) {
            query.query = request.query;
            query.regex = request.regex;
            query.case_sensitive = request.case_sensitive;
            query.whole_word = request.whole_word;
            query.generation = query.generation.wrapping_add(1).max(1);
            query.generation
        } else {
            commands.entity(entity).insert(ExplorerSearchQuery {
                query: request.query,
                regex: request.regex,
                case_sensitive: request.case_sensitive,
                whole_word: request.whole_word,
                generation: 1,
            });
            1
        };
        commands.entity(entity).insert((
            ExplorerSearchResults {
                generation,
                root: request.root,
                files: request.files,
                capped: request.capped,
                collapsed: Vec::new(),
                opened: String::new(),
            },
            Dirty::<ExplorerSearchQuery>::default(),
        ));
        commands.entity(pending_entity).despawn();
    }
}

fn adopt_completed(
    trigger: On<ExplorerSearchCompleted>,
    views: Query<(Entity, Option<&ChildOf>), With<ExplorerDocument>>,
    queries: Query<&ExplorerSearchQuery>,
    existing: Query<&ExplorerSearchResults>,
    visibility: Query<&StackExplorerVisibility>,
    panel: Option<Single<&ExplorerPanelDefaults>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok(query) = queries.get(entity) else {
        return;
    };
    if query.generation != trigger.generation
        || query.query != trigger.query
        || query.regex != trigger.regex
        || query.case_sensitive != trigger.case_sensitive
        || query.whole_word != trigger.whole_word
    {
        return;
    }
    let previous = existing
        .get(entity)
        .ok()
        .filter(|results| results.generation == trigger.generation);
    let (collapsed, opened) = match previous {
        Some(results) => (results.collapsed.clone(), results.opened.clone()),
        None => (Vec::new(), String::new()),
    };
    if previous.is_none()
        && let Ok((_, parent)) = views.get(entity)
    {
        let scope = parent.map(ChildOf::parent).unwrap_or(entity);
        let default_visible = panel.is_some_and(|panel| panel.default_visible);
        let explorer_visible = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(default_visible);
        if !explorer_visible {
            commands
                .entity(scope)
                .insert(StackExplorerVisibility { visible: true });
            for (view, parent) in &views {
                let view_scope = parent.map(ChildOf::parent).unwrap_or(view);
                if view_scope == scope {
                    commands.entity(view).remove::<ExplorerPanelSent>();
                }
            }
        }
        commands.trigger(ExplorerFindInFilesRequest { entity });
    }
    commands.entity(entity).insert((
        ExplorerSearchResults {
            generation: trigger.generation,
            root: trigger.root.clone(),
            files: trigger.files.clone(),
            capped: trigger.capped,
            collapsed,
            opened,
        },
        Dirty::<ExplorerSearchQuery>::default(),
    ));
}

fn emit(
    query: Populated<
        (Entity, &ExplorerSearchQuery, Option<&ExplorerSearchResults>),
        (
            With<ExplorerSearchQuery>,
            With<Dirty<ExplorerSearchQuery>>,
            With<PageReady>,
        ),
    >,
    If(browsers): If<NonSend<Browsers>>,
    documents: Query<(), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    for (entity, form, results) in &query {
        if !documents.contains(entity) || !can_emit_to(&browsers, &entity) {
            continue;
        }
        let event = match results {
            Some(results) => ExplorerSearchEvent {
                root: results.root.clone(),
                query: form.query.clone(),
                regex: form.regex,
                case_sensitive: form.case_sensitive,
                whole_word: form.whole_word,
                files: results.files.clone(),
                capped: results.capped,
                collapsed: results.collapsed.clone(),
                opened: results.opened.clone(),
            },
            None => ExplorerSearchEvent {
                query: form.query.clone(),
                regex: form.regex,
                case_sensitive: form.case_sensitive,
                whole_word: form.whole_word,
                ..Default::default()
            },
        };
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &event));
        commands
            .entity(entity)
            .remove::<Dirty<ExplorerSearchQuery>>();
    }
}
