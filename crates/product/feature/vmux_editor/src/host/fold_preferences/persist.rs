use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationCompleted, OperationTarget, OperationTargetRevision, Revision};

use super::{
    Accepted, Collapsed, FileId, FoldSet, Loaded, Record, Retry, Root, SaveCompleted, SaveRequest,
    Saving, Scope, Snapshot, State, UpdateRequest,
};

pub(super) struct PersistPlugin;

impl Plugin for PersistPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (mutate, ApplyDeferred).chain().in_set(FoldSet::Mutate),
        )
        .add_systems(Update, (finish, save).chain().in_set(FoldSet::Save));
    }
}

#[allow(clippy::type_complexity)]
fn mutate(
    mut requests: MessageReader<UpdateRequest>,
    mut roots: Query<(&Root, &Scope, Option<&mut State>), With<Loaded>>,
    mut records: Query<
        (
            Entity,
            &FileId,
            &ChildOf,
            &mut Collapsed,
            Option<&mut Revision>,
        ),
        With<Record>,
    >,
    mut commands: Commands,
) {
    let mut pending: Vec<_> = requests.read().collect();
    pending.sort_by(|left, right| {
        left.ticket
            .owner
            .cmp(&right.ticket.owner)
            .then_with(|| left.file.0.cmp(&right.file.0))
    });
    for group in pending
        .chunk_by(|left, right| left.ticket.owner == right.ticket.owner && left.file == right.file)
    {
        let ticket = &group[0].ticket;
        let Ok((root, scope, mut state)) = roots.get_mut(ticket.owner) else {
            continue;
        };
        if root.0 != scope.0.path {
            continue;
        }
        let mut found = None;
        let mut duplicate = false;
        for (entity, id, parent, _, _) in records.iter() {
            if parent.parent() != ticket.owner || *id != group[0].file {
                continue;
            }
            if found.is_some() {
                duplicate = true;
                break;
            }
            found = Some(entity);
        }
        if duplicate {
            continue;
        }
        let (mut collapsed, mut revision) = match found {
            Some(entity) => {
                let Ok((_, _, _, collapsed, revision)) = records.get(entity) else {
                    continue;
                };
                (collapsed.clone(), revision.copied().unwrap_or_default())
            }
            None => (Collapsed::default(), Revision::default()),
        };
        let mut changed = false;
        for request in group {
            if request.ticket != scope.0 {
                continue;
            }
            let previous = collapsed.clone();
            for line in &request.mutation.expand {
                collapsed.0.remove(line);
            }
            collapsed.0.extend(&request.mutation.collapse);
            if collapsed == previous {
                continue;
            }
            revision = revision.saturating_next();
            changed = true;
            if let Some(state) = state.as_mut() {
                let revision = state
                    .loaded
                    .unwrap_or_default()
                    .max(state.dirty.unwrap_or_default())
                    .max(state.saving.unwrap_or_default());
                state.dirty = Some(revision.saturating_add(1));
            }
        }
        if !changed {
            continue;
        }
        match found {
            Some(entity) => {
                let Ok((_, _, _, mut current, current_revision)) = records.get_mut(entity) else {
                    continue;
                };
                *current = collapsed;
                match current_revision {
                    Some(mut current) => *current = revision,
                    None => {
                        commands.entity(entity).insert(revision);
                    }
                }
            }
            None => {
                commands.spawn((
                    Record,
                    group[0].file.clone(),
                    collapsed,
                    revision,
                    ChildOf(ticket.owner),
                ));
            }
        }
    }
}

fn finish(
    mut completed: MessageReader<SaveCompleted>,
    mut roots: Query<(&Root, &Scope, &Saving, &mut State)>,
    mut commands: Commands,
) {
    for completion in completed.read() {
        let ticket = &completion.ticket;
        let Ok((root, scope, saving, mut state)) = roots.get_mut(ticket.owner) else {
            continue;
        };
        if root.0 != ticket.path
            || scope.0 != *ticket
            || saving.ticket != *ticket
            || saving.operation != completion.operation
            || saving.revision != completion.revision
        {
            continue;
        }
        match &completion.result {
            Ok(()) => {
                if state.saving == Some(completion.revision) {
                    state.loaded = Some(completion.revision);
                    state.saving = None;
                    state.error = None;
                }
            }
            Err(error) => {
                if state.saving == Some(completion.revision) {
                    state.saving = None;
                    state.dirty = Some(state.dirty.unwrap_or_default().max(completion.revision));
                    state.error = Some(error.clone());
                }
            }
        }
        commands.entity(ticket.owner).remove::<Saving>();
        commands.entity(completion.operation).remove::<Accepted>();
        commands.trigger(OperationCompleted::from_result(
            completion.operation,
            &completion.result,
        ));
    }
}

type SaveRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Scope,
        &'static mut State,
        Has<Retry>,
    ),
    With<Loaded>,
>;

fn save(
    mut roots: SaveRoots,
    records: Query<(&FileId, &Collapsed, &ChildOf), With<Record>>,
    mut requests: MessageWriter<SaveRequest>,
    mut commands: Commands,
) {
    for (owner, root, scope, mut state, retry) in &mut roots {
        if root.0 != scope.0.path || (state.error.is_some() && !retry) {
            continue;
        }
        if state.phase != vmux_ecs::store::Phase::Ready || state.saving.is_some() {
            continue;
        }
        let Some(revision) = state.dirty.take() else {
            continue;
        };
        state.saving = Some(revision);
        let mut snapshot = Snapshot::default();
        let mut seen = HashSet::new();
        let mut duplicate = false;
        for (file, collapsed, parent) in &records {
            if parent.parent() != owner {
                continue;
            }
            if !seen.insert(&file.0) {
                duplicate = true;
                break;
            }
            if !collapsed.0.is_empty() {
                snapshot.files.insert(
                    file.0.to_string_lossy().into_owned(),
                    collapsed.0.iter().copied().collect(),
                );
            }
        }
        if duplicate {
            if state.saving == Some(revision) {
                state.saving = None;
                state.dirty = Some(state.dirty.unwrap_or_default().max(revision));
                state.error = Some("duplicate fold file identity".into());
            }
            commands.entity(owner).remove::<Retry>();
            continue;
        }
        let ticket = scope.0.clone();
        let operation = commands
            .spawn((
                Operation::bundle("fold.save").unwrap().running(),
                OperationTarget::new(owner),
                OperationTargetRevision(revision),
                Accepted(ticket.clone()),
            ))
            .id();
        commands.entity(owner).remove::<Retry>().insert(Saving {
            operation,
            ticket: ticket.clone(),
            revision,
        });
        requests.write(SaveRequest {
            ticket,
            operation,
            revision,
            snapshot,
        });
    }
}
