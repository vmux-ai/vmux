use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

pub use model::{
    BufferPoint, DisplayMapBuffer, DisplayMapSet, DisplayPoint, DisplayProjection,
    DisplayProjectionUpdated, DisplayRow, FoldCollapsed, FoldSpan, InlineBlock, InlineBlockKind,
    InlineBlockPlacement, SetSoftWrapRequest, SoftWrapConfig, ToggleFoldRequest,
};
pub use query::{BufferPointOf, DisplayPointOf};

use build::{BlockSpec, FoldSpec, ProjectionBuild};

mod build;
mod model;
mod query;

pub struct DisplayMapPlugin;

impl Plugin for DisplayMapPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ToggleFoldRequest>()
            .add_message::<SetSoftWrapRequest>()
            .add_message::<DisplayProjectionUpdated>()
            .configure_sets(
                Update,
                (DisplayMapSet::Command, DisplayMapSet::Reconcile).chain(),
            )
            .add_systems(
                Update,
                (toggle_folds, set_soft_wrap).in_set(DisplayMapSet::Command),
            )
            .add_systems(Update, reconcile.in_set(DisplayMapSet::Reconcile));
    }
}

fn toggle_folds(
    mut requests: MessageReader<ToggleFoldRequest>,
    folds: Query<Has<FoldCollapsed>, With<FoldSpan>>,
    mut commands: Commands,
) {
    let mut states: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        if let Some((_, next)) = states.get_mut(&request.fold) {
            *next = !*next;
        } else if let Ok(initial) = folds.get(request.fold) {
            states.insert(request.fold, (initial, !initial));
        }
    }
    for (fold, (initial, next)) in states {
        if next == initial {
            continue;
        }
        if next {
            commands.entity(fold).insert(FoldCollapsed);
        } else {
            commands.entity(fold).remove::<FoldCollapsed>();
        }
    }
}

fn set_soft_wrap(
    mut requests: MessageReader<SetSoftWrapRequest>,
    mut buffers: Query<&mut SoftWrapConfig, With<DisplayMapBuffer>>,
) {
    for request in requests.read() {
        if let Ok(mut config) = buffers.get_mut(request.buffer)
            && *config != request.config
        {
            *config = request.config;
        }
    }
}

fn reconcile(
    mut buffers: Query<(
        Entity,
        Ref<DisplayMapBuffer>,
        Ref<SoftWrapConfig>,
        Option<Ref<Children>>,
        &mut DisplayProjection,
    )>,
    folds: Query<(&ChildOf, Ref<FoldSpan>, Option<Ref<FoldCollapsed>>)>,
    blocks: Query<(Entity, &ChildOf, Ref<InlineBlock>)>,
    mut removed_collapsed: RemovedComponents<FoldCollapsed>,
    mut removed_children: RemovedComponents<Children>,
    mut updated: MessageWriter<DisplayProjectionUpdated>,
) {
    let mut dirty: HashSet<Entity> = HashSet::new();
    for (entity, buffer, config, children, projection) in &buffers {
        let children_changed = children.as_ref().is_some_and(Ref::is_changed);
        if buffer.is_changed()
            || config.is_changed()
            || children_changed
            || projection.rows.is_empty()
        {
            dirty.insert(entity);
        }
    }
    for (parent, fold, collapsed) in &folds {
        if fold.is_changed() || collapsed.as_ref().is_some_and(Ref::is_changed) {
            dirty.insert(parent.parent());
        }
    }
    for fold_entity in removed_collapsed.read() {
        if let Ok((parent, _, _)) = folds.get(fold_entity) {
            dirty.insert(parent.parent());
        }
    }
    for (_, parent, block) in &blocks {
        if block.is_changed() {
            dirty.insert(parent.parent());
        }
    }
    for buffer_entity in removed_children.read() {
        dirty.insert(buffer_entity);
    }
    if dirty.is_empty() {
        return;
    }
    let mut folds_by_buffer: HashMap<Entity, Vec<FoldSpec>> = HashMap::new();
    for (parent, fold, collapsed) in &folds {
        let buffer = parent.parent();
        if collapsed.is_some() && dirty.contains(&buffer) {
            folds_by_buffer.entry(buffer).or_default().push(FoldSpec {
                start_line: fold.start_line,
                end_line: fold.end_line,
            });
        }
    }
    let mut blocks_by_buffer: HashMap<Entity, Vec<BlockSpec>> = HashMap::new();
    for (entity, parent, block) in &blocks {
        let buffer = parent.parent();
        if dirty.contains(&buffer) {
            blocks_by_buffer.entry(buffer).or_default().push(BlockSpec {
                entity,
                anchor_line: block.anchor_line,
                height_rows: block.height_rows,
                kind: block.kind,
                placement: block.placement,
            });
        }
    }
    for (entity, buffer, config, _, mut projection) in &mut buffers {
        if !dirty.contains(&entity) {
            continue;
        }
        let fold_specs = folds_by_buffer
            .get(&entity)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut block_specs = blocks_by_buffer.remove(&entity).unwrap_or_default();
        let _ = ProjectionBuild::from((
            &*buffer,
            *config,
            fold_specs,
            block_specs.as_mut_slice(),
            &mut *projection,
        ));
        updated.write(DisplayProjectionUpdated {
            buffer: entity,
            total_rows: projection.total_rows,
            revision: buffer.revision,
        });
    }
}
