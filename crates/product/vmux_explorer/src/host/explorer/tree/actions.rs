use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{Dirty, UiEvent};

use super::{EnsureTreeDir, ExplorerTreeDirRefresh, ExplorerTreeSubtreeEvict, RevealTreePath};
use crate::host::explorer::{
    ExplorerFocusState, ExplorerTree, ExplorerTreeChanged, ExplorerTreeTouched, ExplorerTreeUsers,
    RevealCurrent, TreeDirectory, TreeDirectoryExpanded, UsesExplorerTree,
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
            .insert(Dirty::<ExplorerTree>::default());
    }
}

fn toggle(
    trigger: On<UiEvent<ExplorerTreeToggle>>,
    query: Query<&UsesExplorerTree>,
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(Entity, &ChildOf, &TreeDirectory, Has<TreeDirectoryExpanded>)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let existing = directories
        .iter()
        .find(|(_, parent, dir, _)| parent.parent() == tree_of.0 && dir.path == path);
    if let Some((dir_entity, _, _, true)) = existing {
        if let Ok(mut tree) = trees.get_mut(tree_of.0) {
            let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
        }
        commands
            .entity(dir_entity)
            .remove::<TreeDirectoryExpanded>();
        commands.trigger(ExplorerTreeChanged(tree_of.0));
        return;
    }
    let allowed = trees.get(tree_of.0).is_ok_and(|tree| {
        vmux_path::ScopedPath::try_from((tree.root.as_ref(), path.as_ref())).is_ok()
    });
    if !allowed {
        return;
    }
    commands.trigger(EnsureTreeDir {
        tree: tree_of.0,
        path,
        expand: true,
        force: false,
        notify: false,
    });
    commands.trigger(ExplorerTreeChanged(tree_of.0));
}

fn prefetch(
    trigger: On<UiEvent<ExplorerTreePrefetch>>,
    query: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let allowed = trees.get(tree_of.0).is_ok_and(|tree| {
        vmux_path::ScopedPath::try_from((tree.root.as_ref(), path.as_ref())).is_ok()
    });
    if allowed {
        commands.trigger(EnsureTreeDir {
            tree: tree_of.0,
            path,
            expand: false,
            force: false,
            notify: true,
        });
    }
}

fn refresh(
    trigger: On<UiEvent<ExplorerTreeRefresh>>,
    query: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    directories: Query<(&ChildOf, &TreeDirectory), With<TreeDirectoryExpanded>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = PathBuf::from(&trigger.event().payload.path);
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let allowed = trees.get(tree_of.0).is_ok_and(|tree| {
        vmux_path::ScopedPath::try_from((tree.root.as_ref(), path.as_ref())).is_ok()
    });
    if !allowed {
        return;
    }
    let mut targets = vec![path.clone()];
    for (parent, dir) in &directories {
        if parent.parent() == tree_of.0 && dir.path != path && dir.path.starts_with(&path) {
            targets.push(dir.path.clone());
        }
    }
    for target in targets {
        commands.trigger(EnsureTreeDir {
            tree: tree_of.0,
            path: target,
            expand: false,
            force: true,
            notify: true,
        });
    }
}

fn evict_subtree(
    trigger: On<ExplorerTreeSubtreeEvict>,
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(Entity, &ChildOf, &TreeDirectory)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let tree_entity = trigger.tree;
    let path = &trigger.path;
    let Ok(mut tree) = trees.get_mut(tree_entity) else {
        return;
    };
    let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
    let mut to_remove = Vec::new();
    for (dir_entity, parent, dir) in &directories {
        if parent.parent() == tree_entity && dir.path.starts_with(path) {
            to_remove.push(dir_entity);
        }
    }
    for dir_entity in to_remove {
        commands.entity(dir_entity).despawn();
    }
    commands.trigger(ExplorerTreeChanged(tree_entity));
}

fn refresh_directory(trigger: On<ExplorerTreeDirRefresh>, mut commands: Commands) {
    commands.trigger(EnsureTreeDir {
        tree: trigger.tree,
        path: trigger.path.clone(),
        expand: false,
        force: true,
        notify: true,
    });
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
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok((view, mut state, tree_of)) = query.get_mut(entity) else {
        return;
    };
    commands.trigger(RevealTreePath {
        entity,
        tree: tree_of.0,
        path: view.path.clone(),
    });
    if browsers
        .as_deref()
        .is_some_and(|browsers| can_emit_to(browsers, &entity))
    {
        state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
        let effect = ExplorerFocusEvent {
            revision: state.focus_revision,
            path: view.path.to_string_lossy().into_owned(),
            reveal: trigger.event().reveal,
        };
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &effect));
    }
}

fn collapse_all(
    trigger: On<UiEvent<ExplorerCollapseAll>>,
    query: Query<&UsesExplorerTree>,
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(Entity, &ChildOf, &TreeDirectory), With<TreeDirectoryExpanded>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(tree_of) = query.get(entity) else {
        return;
    };
    let root = match trees.get_mut(tree_of.0) {
        Ok(mut tree) => {
            let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
            tree.root.clone()
        }
        Err(_) => return,
    };
    let mut collapsed = Vec::new();
    for (dir_entity, parent, dir) in &directories {
        if parent.parent() == tree_of.0 && dir.path != root {
            collapsed.push(dir_entity);
        }
    }
    for dir_entity in collapsed {
        commands
            .entity(dir_entity)
            .remove::<TreeDirectoryExpanded>();
    }
    commands.trigger(ExplorerTreeChanged(tree_of.0));
}
