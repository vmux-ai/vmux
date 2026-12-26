use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::event::{
    ExplorerDocument, ExplorerNavigateRequest, ExplorerSearchCancelRequest, ExplorerSearchClear,
    ExplorerSearchCollapseAll, ExplorerSearchDraftRequest, ExplorerSearchGroupToggle,
    ExplorerSearchOpen, ExplorerSearchRequest, ExplorerSearchRunRequest,
};
use vmux_ecs::{Dirty, UiEvent};

use super::{ExplorerSearchQuery, ExplorerSearchResults};

pub(super) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open)
            .add_observer(toggle_group)
            .add_observer(collapse_all)
            .add_observer(clear)
            .add_observer(draft)
            .add_observer(begin)
            .add_systems(Update, clear_opened_on_document_change);
    }
}

fn draft(
    trigger: On<UiEvent<ExplorerSearchDraftRequest>>,
    mut queries: Query<&mut ExplorerSearchQuery>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    if let Ok(mut query) = queries.get_mut(entity) {
        if query.query == request.query
            && query.regex == request.regex
            && query.case_sensitive == request.case_sensitive
            && query.whole_word == request.whole_word
        {
            return;
        }
        query.query = request.query.clone();
        query.regex = request.regex;
        query.case_sensitive = request.case_sensitive;
        query.whole_word = request.whole_word;
        query.generation = query.generation.wrapping_add(1).max(1);
    } else {
        commands.entity(entity).insert(ExplorerSearchQuery {
            query: request.query.clone(),
            regex: request.regex,
            case_sensitive: request.case_sensitive,
            whole_word: request.whole_word,
            generation: 1,
        });
    }
    commands.trigger(ExplorerSearchCancelRequest { entity });
    commands
        .entity(entity)
        .remove::<ExplorerSearchResults>()
        .insert(Dirty::<ExplorerSearchQuery>::new());
}

fn begin(
    trigger: On<UiEvent<ExplorerSearchRequest>>,
    mut queries: Query<&mut ExplorerSearchQuery>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    let generation = if let Ok(mut query) = queries.get_mut(entity) {
        query.query = request.query.clone();
        query.regex = request.regex;
        query.case_sensitive = request.case_sensitive;
        query.whole_word = request.whole_word;
        query.generation = query.generation.wrapping_add(1).max(1);
        query.generation
    } else {
        commands.entity(entity).insert(ExplorerSearchQuery {
            query: request.query.clone(),
            regex: request.regex,
            case_sensitive: request.case_sensitive,
            whole_word: request.whole_word,
            generation: 1,
        });
        1
    };
    commands.trigger(ExplorerSearchCancelRequest { entity });
    commands
        .entity(entity)
        .remove::<ExplorerSearchResults>()
        .insert(Dirty::<ExplorerSearchQuery>::new());
    commands.trigger(ExplorerSearchRunRequest {
        entity,
        generation,
        query: request.query.clone(),
        regex: request.regex,
        case_sensitive: request.case_sensitive,
        whole_word: request.whole_word,
    });
}

fn open(
    trigger: On<UiEvent<ExplorerSearchOpen>>,
    mut results: Query<&mut ExplorerSearchResults>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    if let Ok(mut search) = results.get_mut(entity) {
        search.opened =
            vmux_ecs::event::ExplorerSearchMatch::key_at(&request.path, request.line, request.col);
        commands
            .entity(entity)
            .insert(Dirty::<ExplorerSearchQuery>::new());
    }
    let line = request.line.saturating_sub(1);
    commands.trigger(ExplorerNavigateRequest {
        entity,
        path: PathBuf::from(&request.path),
        top_line: line,
        selection: Some((line, request.col, request.end_col)),
    });
}

fn toggle_group(
    trigger: On<UiEvent<ExplorerSearchGroupToggle>>,
    mut results: Query<&mut ExplorerSearchResults>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut search) = results.get_mut(entity) else {
        return;
    };
    let path = &trigger.event().payload.path;
    if let Some(index) = search.collapsed.iter().position(|entry| entry == path) {
        search.collapsed.remove(index);
    } else {
        search.collapsed.push(path.clone());
    }
    commands
        .entity(entity)
        .insert(Dirty::<ExplorerSearchQuery>::new());
}

fn collapse_all(
    trigger: On<UiEvent<ExplorerSearchCollapseAll>>,
    mut results: Query<&mut ExplorerSearchResults>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut search) = results.get_mut(entity) else {
        return;
    };
    let mut collapsed = Vec::with_capacity(search.files.len());
    for file in &search.files {
        collapsed.push(file.path.clone());
    }
    search.collapsed = collapsed;
    commands
        .entity(entity)
        .insert(Dirty::<ExplorerSearchQuery>::new());
}

fn clear(
    trigger: On<UiEvent<ExplorerSearchClear>>,
    mut queries: Query<&mut ExplorerSearchQuery>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if let Ok(mut query) = queries.get_mut(entity) {
        query.query.clear();
        query.regex = false;
        query.case_sensitive = false;
        query.whole_word = false;
        query.generation = query.generation.wrapping_add(1).max(1);
    } else {
        commands.entity(entity).insert(ExplorerSearchQuery {
            generation: 1,
            ..Default::default()
        });
    }
    commands.trigger(ExplorerSearchCancelRequest { entity });
    commands
        .entity(entity)
        .remove::<ExplorerSearchResults>()
        .insert(Dirty::<ExplorerSearchQuery>::new());
}

fn clear_opened_on_document_change(
    mut results: Populated<
        (Entity, &ExplorerDocument, &mut ExplorerSearchResults),
        Changed<ExplorerDocument>,
    >,
    mut commands: Commands,
) {
    for (entity, document, mut search) in &mut results {
        if search.opened.is_empty() {
            continue;
        }
        let path = document.path.to_string_lossy();
        let prefix = format!("{path}:");
        if search.opened.starts_with(&prefix) {
            continue;
        }
        search.opened.clear();
        commands
            .entity(entity)
            .insert(Dirty::<ExplorerSearchQuery>::new());
    }
}
