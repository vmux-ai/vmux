use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::*;
use vmux_ecs::{Dirty, UiEvent};

use super::{ExplorerTreeActions, ExplorerTreeDirRefresh, ExplorerTreeSubtreeEvict};
use crate::host::explorer::{
    ExplorerFocusState, ExplorerTree, ExplorerTreeChanged, ExplorerTreeUsers, RevealCurrent,
    TreeDirectoryExpanded, UsesExplorerTree,
};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(mark_dirty)
            .add_observer(request_reveal)
            .add_observer(reveal_current)
            .add_observer(collapse_all)
            .add_observer(toggle)
            .add_observer(prefetch)
            .add_observer(refresh)
            .add_observer(evict_subtree)
            .add_observer(refresh_directory);
    }
}

fn mark_dirty(
    trigger: On<ExplorerTreeChanged>,
    trees: Query<&ExplorerTreeUsers>,
    mut commands: Commands,
) {
    let Ok(views) = trees.get(trigger.event().0) else {
        return;
    };
    for entity in &views.0 {
        commands
            .entity(*entity)
            .insert(Dirty::<ExplorerTree>::new());
    }
}

fn toggle(
    trigger: On<UiEvent<ExplorerTreeToggle>>,
    query: Query<&UsesExplorerTree>,
    mut actions: ExplorerTreeActions,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let existing = actions.find_directory(tree_of.0, &path);
    if let Some((dir_entity, true, _, _)) = existing {
        if let Ok((_, mut tree)) = actions.trees.get_mut(tree_of.0) {
            let _ = super::super::ExplorerTreeTouched::from((&mut *tree, actions.clock.as_deref()));
        }
        actions
            .commands
            .entity(dir_entity)
            .remove::<TreeDirectoryExpanded>();
        actions.commands.trigger(ExplorerTreeChanged(tree_of.0));
        return;
    }
    let allowed = actions
        .trees
        .get(tree_of.0)
        .is_ok_and(|(_, tree)| vmux_path::ScopedPath::resolve(&tree.root, &path).is_ok());
    if !allowed {
        return;
    }
    actions.ensure_and_load(tree_of.0, &path, true, false);
    actions.commands.trigger(ExplorerTreeChanged(tree_of.0));
}

fn prefetch(
    trigger: On<UiEvent<ExplorerTreePrefetch>>,
    query: Query<&UsesExplorerTree>,
    mut actions: ExplorerTreeActions,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let allowed = actions
        .trees
        .get(tree_of.0)
        .is_ok_and(|(_, tree)| vmux_path::ScopedPath::resolve(&tree.root, &path).is_ok());
    if allowed && actions.ensure_and_load(tree_of.0, &path, false, false) {
        actions.commands.trigger(ExplorerTreeChanged(tree_of.0));
    }
}

fn refresh(
    trigger: On<UiEvent<ExplorerTreeRefresh>>,
    query: Query<&UsesExplorerTree>,
    mut actions: ExplorerTreeActions,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let allowed = actions
        .trees
        .get(tree_of.0)
        .is_ok_and(|(_, tree)| vmux_path::ScopedPath::resolve(&tree.root, &path).is_ok());
    if !allowed {
        return;
    }
    let mut targets = vec![path.clone()];
    for (_, parent, dir, expanded, _, _) in &actions.directories {
        if parent.parent() == tree_of.0
            && expanded
            && dir.path != path
            && dir.path.starts_with(&path)
        {
            targets.push(dir.path.clone());
        }
    }
    let mut changed = false;
    for target in targets {
        changed |= actions.ensure_and_load(tree_of.0, &target, false, true);
    }
    if changed {
        actions.commands.trigger(ExplorerTreeChanged(tree_of.0));
    }
}

fn evict_subtree(trigger: On<ExplorerTreeSubtreeEvict>, mut actions: ExplorerTreeActions) {
    let tree_entity = trigger.tree;
    let path = &trigger.path;
    let Ok((_, mut tree)) = actions.trees.get_mut(tree_entity) else {
        return;
    };
    let _ = super::super::ExplorerTreeTouched::from((&mut *tree, actions.clock.as_deref()));
    let mut to_remove = Vec::new();
    for (dir_entity, parent, dir, _, _, _) in &actions.directories {
        if parent.parent() == tree_entity && dir.path.starts_with(path) {
            to_remove.push(dir_entity);
        }
    }
    for dir_entity in to_remove {
        actions.commands.entity(dir_entity).despawn();
    }
    actions.commands.trigger(ExplorerTreeChanged(tree_entity));
}

fn refresh_directory(trigger: On<ExplorerTreeDirRefresh>, mut actions: ExplorerTreeActions) {
    let tree_entity = trigger.tree;
    if actions.ensure_and_load(tree_entity, &trigger.path, false, true) {
        actions.commands.trigger(ExplorerTreeChanged(tree_entity));
    }
}

fn request_reveal(trigger: On<UiEvent<ExplorerRevealCurrent>>, mut commands: Commands) {
    commands.trigger(RevealCurrent {
        entity: trigger.event().page,
        reveal: ExplorerReveal::Requested,
    });
}

fn reveal_current(
    trigger: On<RevealCurrent>,
    mut query: Query<(
        &ExplorerDocument,
        &mut ExplorerFocusState,
        &UsesExplorerTree,
    )>,
    mut actions: ExplorerTreeActions,
    browsers: Option<NonSend<Browsers>>,
) {
    let entity = trigger.event().entity;
    let Ok((view, mut state, tree_of)) = query.get_mut(entity) else {
        return;
    };
    actions.reveal(entity, &view.path, &mut state, tree_of.0);
    if browsers
        .as_deref()
        .is_some_and(|browsers| browsers.can_emit_to(&entity))
    {
        state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
        let effect = vmux_contract::event::ExplorerFocusEvent {
            revision: state.focus_revision,
            path: view.path.to_string_lossy().into_owned(),
            reveal: trigger.event().reveal,
        };
        actions
            .commands
            .trigger(vmux_contract::FileUiStateWrite::from_event(entity, &effect));
    }
}

fn collapse_all(
    trigger: On<UiEvent<ExplorerCollapseAll>>,
    query: Query<&UsesExplorerTree>,
    mut actions: ExplorerTreeActions,
) {
    let entity = trigger.event().page;
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let root = match actions.trees.get_mut(tree_of.0) {
        Ok((_, mut tree)) => {
            let _ = super::super::ExplorerTreeTouched::from((&mut *tree, actions.clock.as_deref()));
            tree.root.clone()
        }
        Err(_) => return,
    };
    let mut collapsed = Vec::new();
    for (dir_entity, parent, dir, expanded, _, _) in &actions.directories {
        if parent.parent() == tree_of.0 && expanded && dir.path != root {
            collapsed.push(dir_entity);
        }
    }
    for dir_entity in collapsed {
        actions
            .commands
            .entity(dir_entity)
            .remove::<TreeDirectoryExpanded>();
    }
    actions.commands.trigger(ExplorerTreeChanged(tree_of.0));
}
