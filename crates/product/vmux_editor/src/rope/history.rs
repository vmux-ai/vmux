use std::collections::HashMap;
use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::Rope;
use super::cursor::{
    CanonicalSelection, CursorRange, CursorSelection, EditCommitted, MultiCursorSet, RopeBuffer,
};

pub struct UndoHistoryPlugin;

impl Plugin for UndoHistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<EditCommitted>()
            .add_message::<BeginTransactionRequest>()
            .add_message::<UndoRequest>()
            .add_message::<RedoRequest>()
            .add_message::<HistoryChanged>()
            .configure_sets(
                Update,
                (
                    UndoHistorySet::Begin,
                    UndoHistorySet::Record,
                    UndoHistorySet::Undo,
                    UndoHistorySet::Redo,
                )
                    .chain(),
            )
            .configure_sets(Update, UndoHistorySet::Record.after(MultiCursorSet::Edit))
            .add_systems(Update, begin_transactions.in_set(UndoHistorySet::Begin))
            .add_systems(Update, record_edits.in_set(UndoHistorySet::Record))
            .add_systems(Update, apply_undo.in_set(UndoHistorySet::Undo))
            .add_systems(Update, apply_redo.in_set(UndoHistorySet::Redo));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UndoHistorySet {
    Begin,
    Record,
    Undo,
    Redo,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(HistoryStack)]
pub struct HistoryConfig {
    pub max_entries: usize,
    pub coalesce_window_ms: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            max_entries: 1000,
            coalesce_window_ms: 500,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HistorySnapshot {
    pub rope: Rope,
    pub ranges: Vec<CursorRange>,
    pub primary: usize,
    pub group_id: u64,
    pub timestamp_ms: u64,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryStack {
    pub undo: Vec<Entity>,
    pub redo: Vec<Entity>,
    pub next_group_id: u64,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeginTransactionRequest {
    pub buffer: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndoRequest {
    pub buffer: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RedoRequest {
    pub buffer: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryChanged {
    pub buffer: Entity,
    pub undo_len: usize,
    pub redo_len: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct CoalesceCheck(bool);

fn begin_transactions(
    mut requests: MessageReader<BeginTransactionRequest>,
    mut stacks: Query<&mut HistoryStack>,
) {
    for request in requests.read() {
        if let Ok(mut stack) = stacks.get_mut(request.buffer) {
            stack.next_group_id = stack.next_group_id.wrapping_add(1);
        }
    }
}

fn record_edits(
    mut committed: MessageReader<EditCommitted>,
    mut buffers: Query<(&mut HistoryStack, Option<&HistoryConfig>)>,
    mut snapshots: Query<&mut HistorySnapshot>,
    mut commands: Commands,
    mut changed: MessageWriter<HistoryChanged>,
) {
    let mut pending: HashMap<Entity, Vec<HistorySnapshot>> = HashMap::new();
    for edit in committed.read() {
        let Ok((mut stack, config)) = buffers.get_mut(edit.buffer) else {
            continue;
        };
        let config = config.copied().unwrap_or_default();
        for stale in stack.redo.drain(..) {
            commands.entity(stale).despawn();
        }
        if config.max_entries == 0 {
            for stale in stack.undo.drain(..) {
                commands.entity(stale).despawn();
            }
            pending.remove(&edit.buffer);
            changed.write(HistoryChanged {
                buffer: edit.buffer,
                undo_len: 0,
                redo_len: 0,
            });
            continue;
        }
        let next_group = stack.next_group_id;
        let pending_entries = pending.entry(edit.buffer).or_default();
        let (coalesced, same_group) = if let Some(last) = pending_entries.last_mut() {
            let can_coalesce =
                CoalesceCheck::from((&*last, config, next_group, edit.timestamp_ms)).0;
            if can_coalesce {
                last.timestamp_ms = edit.timestamp_ms;
            }
            (can_coalesce, last.group_id == next_group)
        } else if let Some(last_entity) = stack.undo.last().copied()
            && let Ok(mut last) = snapshots.get_mut(last_entity)
        {
            let can_coalesce =
                CoalesceCheck::from((&*last, config, next_group, edit.timestamp_ms)).0;
            if can_coalesce {
                last.timestamp_ms = edit.timestamp_ms;
            }
            (can_coalesce, last.group_id == next_group)
        } else {
            (false, false)
        };
        if !coalesced {
            if same_group {
                stack.next_group_id = stack.next_group_id.wrapping_add(1);
            }
            pending_entries.push(HistorySnapshot {
                rope: edit.before_rope.clone(),
                ranges: edit.before_ranges.clone(),
                primary: edit.before_primary,
                group_id: stack.next_group_id,
                timestamp_ms: edit.timestamp_ms,
            });
        }
        let undo_len = (stack.undo.len() + pending_entries.len()).min(config.max_entries);
        changed.write(HistoryChanged {
            buffer: edit.buffer,
            undo_len,
            redo_len: 0,
        });
    }
    for (buffer, entries) in pending {
        let Ok((mut stack, config)) = buffers.get_mut(buffer) else {
            continue;
        };
        let max_entries = config.copied().unwrap_or_default().max_entries;
        for entry in entries {
            let entity = commands.spawn((entry, ChildOf(buffer))).id();
            stack.undo.push(entity);
        }
        if stack.undo.len() > max_entries {
            let excess = stack.undo.len() - max_entries;
            for stale in stack.undo.drain(0..excess) {
                commands.entity(stale).despawn();
            }
        }
    }
}

fn apply_undo(
    mut requests: MessageReader<UndoRequest>,
    mut buffers: Query<(
        &mut RopeBuffer,
        &mut CursorSelection,
        &mut HistoryStack,
        Option<&HistoryConfig>,
    )>,
    mut snapshots: Query<&mut HistorySnapshot>,
    mut commands: Commands,
    mut changed: MessageWriter<HistoryChanged>,
) {
    for request in requests.read() {
        let Ok((mut buffer, mut selection, mut stack, config)) = buffers.get_mut(request.buffer)
        else {
            continue;
        };
        let Some(entity) = stack.undo.pop() else {
            continue;
        };
        let Ok(mut snapshot) = snapshots.get_mut(entity) else {
            continue;
        };
        mem::swap(&mut buffer.rope, &mut snapshot.rope);
        mem::swap(&mut selection.ranges, &mut snapshot.ranges);
        mem::swap(&mut selection.primary, &mut snapshot.primary);
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
        let max_entries = config.copied().unwrap_or_default().max_entries;
        if max_entries > 0 {
            stack.redo.push(entity);
            if stack.redo.len() > max_entries {
                let excess = stack.redo.len() - max_entries;
                for stale in stack.redo.drain(0..excess) {
                    commands.entity(stale).despawn();
                }
            }
        } else {
            commands.entity(entity).despawn();
            for stale in stack.redo.drain(..) {
                commands.entity(stale).despawn();
            }
        }
        stack.next_group_id = stack.next_group_id.wrapping_add(1);
        changed.write(HistoryChanged {
            buffer: request.buffer,
            undo_len: stack.undo.len(),
            redo_len: stack.redo.len(),
        });
    }
}

fn apply_redo(
    mut requests: MessageReader<RedoRequest>,
    mut buffers: Query<(
        &mut RopeBuffer,
        &mut CursorSelection,
        &mut HistoryStack,
        Option<&HistoryConfig>,
    )>,
    mut snapshots: Query<&mut HistorySnapshot>,
    mut commands: Commands,
    mut changed: MessageWriter<HistoryChanged>,
) {
    for request in requests.read() {
        let Ok((mut buffer, mut selection, mut stack, config)) = buffers.get_mut(request.buffer)
        else {
            continue;
        };
        let Some(entity) = stack.redo.pop() else {
            continue;
        };
        let Ok(mut snapshot) = snapshots.get_mut(entity) else {
            continue;
        };
        mem::swap(&mut buffer.rope, &mut snapshot.rope);
        mem::swap(&mut selection.ranges, &mut snapshot.ranges);
        mem::swap(&mut selection.primary, &mut snapshot.primary);
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
        let max_entries = config.copied().unwrap_or_default().max_entries;
        if max_entries > 0 {
            stack.undo.push(entity);
            if stack.undo.len() > max_entries {
                let excess = stack.undo.len() - max_entries;
                for stale in stack.undo.drain(0..excess) {
                    commands.entity(stale).despawn();
                }
            }
        } else {
            commands.entity(entity).despawn();
            for stale in stack.undo.drain(..) {
                commands.entity(stale).despawn();
            }
        }
        stack.next_group_id = stack.next_group_id.wrapping_add(1);
        changed.write(HistoryChanged {
            buffer: request.buffer,
            undo_len: stack.undo.len(),
            redo_len: stack.redo.len(),
        });
    }
}

impl From<(&HistorySnapshot, HistoryConfig, u64, u64)> for CoalesceCheck {
    fn from(
        (last, config, next_group, timestamp_ms): (&HistorySnapshot, HistoryConfig, u64, u64),
    ) -> Self {
        Self(
            config.coalesce_window_ms > 0
                && last.group_id == next_group
                && timestamp_ms >= last.timestamp_ms
                && timestamp_ms - last.timestamp_ms <= config.coalesce_window_ms,
        )
    }
}
