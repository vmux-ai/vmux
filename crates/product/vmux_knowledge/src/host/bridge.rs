use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_api::knowledge::KnowledgeReference;
use vmux_contract::knowledge::{
    ApplyVaultRename, CancelVaultRename, CreateKnowledgeNoteRequest, KnowledgeCompletionRequest,
    KnowledgeCompletionResponse, KnowledgeNoteCreated, LiveKnowledgeVault, NoteGraphResolved,
    PrepareVaultRename, ResolveNoteGraphRequest, VaultRenameCompleted, VaultRenamePrepared,
};
use vmux_ecs::{JobWake, OperationState, Order, TaskPoll};
use vmux_markdown::{DocumentLink, LinkSyntax};
use vmux_path::PathIdentity;

use crate::graph::{
    Anchor, IncomingLinks, KnowledgeNote, Lookup, MatchedAnchorLine, MissingLinkResolution,
    NoteLink, NoteText, ResolvedNoteEntity, UnlinkedMentions,
};
use crate::storage::OpenedVaultNote;
use crate::{
    ApplyKnowledgeRename, KnowledgeBacklink, KnowledgeIndex, KnowledgeReady,
    KnowledgeRenameComplete, KnowledgeRenamePlugin, KnowledgeRenamePrepared, KnowledgeResolvedLink,
    KnowledgeVault, LiveKnowledge, MaterializeKnowledge, PrepareKnowledgeRename, RawSnapshot,
    RetireKnowledge, UserKnowledgeVault,
};

pub(super) struct KnowledgeBridgePlugin;

impl Plugin for KnowledgeBridgePlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if world
            .query::<&LiveKnowledgeVault>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Live knowledge vault"),
                LiveKnowledgeVault::default(),
            ));
        }
        app.add_plugins(KnowledgeRenamePlugin)
            .add_systems(Update, (sync_live_vault, drain_rename_sources))
            .add_observer(create_note)
            .add_observer(complete_wiki)
            .add_observer(resolve_note)
            .add_observer(resolve_note_references)
            .add_observer(prepare_vault_rename)
            .add_observer(on_rename_ready)
            .add_observer(on_rename_prepared)
            .add_observer(apply_vault_rename)
            .add_observer(on_rename_complete)
            .add_observer(cancel_vault_rename);
    }
}

#[derive(Component)]
struct VaultRenameSourceTask(Task<Result<RawSnapshot, String>>);

#[derive(Component)]
struct VaultRenamePaths {
    old: PathBuf,
    new: PathBuf,
}

fn sync_live_vault(
    indexes: Query<Ref<KnowledgeIndex>, With<LiveKnowledge>>,
    mut vaults: Query<&mut LiveKnowledgeVault>,
) {
    let Ok(index) = indexes.single() else {
        return;
    };
    let Some(mut vault) = vaults.iter_mut().next() else {
        return;
    };
    if !index.is_changed() && !index.is_added() {
        return;
    }
    vault.root.clone_from(&index.root);
    vault.loaded = index.loaded;
    vault.revision = vault.revision.wrapping_add(1);
}

fn create_note(trigger: On<CreateKnowledgeNoteRequest>, mut commands: Commands) {
    let entity = trigger.event_target();
    let request = trigger.event();
    let root = KnowledgeVault::from(UserKnowledgeVault).root;
    match OpenedVaultNote::try_from((
        root.as_path(),
        request.path.as_path(),
        request.title.as_str(),
    )) {
        Ok(OpenedVaultNote(Some(path))) => {
            commands.trigger(KnowledgeNoteCreated {
                entity,
                result: Ok(path),
                line: request.line,
            });
        }
        Ok(OpenedVaultNote(None)) => {}
        Err(error) => {
            commands.trigger(KnowledgeNoteCreated {
                entity,
                result: Err(error),
                line: request.line,
            });
        }
    }
}

fn complete_wiki(
    trigger: On<KnowledgeCompletionRequest>,
    indexes: Query<(Entity, &KnowledgeIndex), With<LiveKnowledge>>,
    notes: Query<(&KnowledgeNote, &Name, &Order, &ChildOf)>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok((owner, index)) = indexes.single() else {
        return;
    };
    if !index.loaded || !request.path.starts_with(&index.root) {
        return;
    }
    let prefix = String::from(NoteText(&request.prefix));
    let mut values = Vec::new();
    for (note, name, order, parent) in &notes {
        if parent.parent() != owner {
            continue;
        }
        let title = String::from(NoteText(name.as_str()));
        let relative = String::from(NoteText(&note.relative));
        if prefix.is_empty()
            || title.contains(&prefix)
            || relative.contains(&prefix)
            || note
                .aliases
                .iter()
                .any(|alias| String::from(NoteText(alias)).contains(&prefix))
        {
            values.push((
                !title.starts_with(&prefix),
                name.as_str().to_string(),
                note.relative.clone(),
                order.0,
            ));
        }
    }
    values.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.to_lowercase().cmp(&right.1.to_lowercase()))
            .then(left.3.cmp(&right.3))
    });
    let entries = values
        .into_iter()
        .take(request.limit)
        .map(|(_, title, relative, _)| (title, relative))
        .collect();
    commands.trigger(KnowledgeCompletionResponse {
        entity: trigger.event_target(),
        entries,
        replace_from_col: request.replace_from_col,
        line: request.line,
    });
}

#[derive(Event)]
struct ResolveNoteReferences {
    entity: Entity,
    path: PathBuf,
    links: Vec<(PathBuf, String, Option<u32>, bool)>,
}

fn resolve_note(
    trigger: On<ResolveNoteGraphRequest>,
    indexes: Query<(&KnowledgeIndex, Option<&Lookup>), With<LiveKnowledge>>,
    notes: Query<(&KnowledgeNote, &Name, Option<&Children>)>,
    anchors: Query<&Anchor>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Some((index, lookup)) = indexes
        .single()
        .ok()
        .filter(|(index, _)| index.loaded && request.path.starts_with(&index.root))
    else {
        commands.trigger(NoteGraphResolved {
            entity: trigger.event_target(),
            path: request.path.clone(),
            links: Vec::new(),
            references: Vec::new(),
        });
        return;
    };
    let mut links = Vec::with_capacity(request.links.len());
    for (wiki, target) in &request.links {
        let syntax = if *wiki {
            LinkSyntax::Wiki
        } else {
            LinkSyntax::Markdown
        };
        let parsed = DocumentLink::from(target.as_str());
        let (note_name, anchor) = (parsed.note, parsed.anchor);
        let entity = lookup.and_then(|lookup| {
            ResolvedNoteEntity::from((
                index,
                lookup,
                request.path.as_path(),
                syntax,
                note_name.as_str(),
            ))
            .0
        });
        if let Some((target_note, name, children)) =
            entity.and_then(|entity| notes.get(entity).ok())
        {
            let target_anchors = children
                .map(|cs| cs.iter().filter_map(|c| anchors.get(c).ok()).collect())
                .unwrap_or_default();
            let line = MatchedAnchorLine::from((anchor.as_deref(), target_anchors)).0;
            links.push((
                target_note.path.clone(),
                name.as_str().to_string(),
                line,
                true,
            ));
        } else {
            let missing = KnowledgeResolvedLink::from(MissingLinkResolution(
                Some(index),
                request.path.as_path(),
                syntax,
                note_name.as_str(),
            ));
            links.push((missing.path, missing.title, missing.line, missing.exists));
        }
    }
    commands.trigger(ResolveNoteReferences {
        entity: trigger.event_target(),
        path: request.path.clone(),
        links,
    });
}

fn resolve_note_references(
    trigger: On<ResolveNoteReferences>,
    indexes: Query<(Entity, &KnowledgeIndex, Option<&Lookup>), With<LiveKnowledge>>,
    notes: Query<(
        &KnowledgeNote,
        &Name,
        &Order,
        &ChildOf,
        Option<&IncomingLinks>,
    )>,
    note_links: Query<(&NoteLink, &ChildOf, &Order)>,
    mut commands: Commands,
) {
    let req = trigger.event();
    let Ok((owner, index, lookup)) = indexes.single() else {
        return;
    };
    let canonical_path = PathBuf::from(PathIdentity::resolve(&req.path));
    let target_entity = lookup.and_then(|lookup| {
        ResolvedNoteEntity::from((
            index,
            lookup,
            canonical_path.as_path(),
            LinkSyntax::Wiki,
            "",
        ))
        .0
    });
    let mut backlinks = Vec::new();
    if let Some(target_entity) = target_entity
        && let Ok((target_note, target_name, _, _, incoming)) = notes.get(target_entity)
    {
        if let Some(incoming) = incoming {
            let mut rows = Vec::new();
            for link_entity in incoming.iter() {
                let Ok((link, parent, order)) = note_links.get(link_entity) else {
                    continue;
                };
                let Ok((note, name, source_order, note_owner, _)) = notes.get(parent.parent())
                else {
                    continue;
                };
                if note_owner.parent() == owner {
                    rows.push((
                        source_order.0,
                        order.0,
                        KnowledgeBacklink {
                            path: note.path.clone(),
                            title: name.as_str().to_string(),
                            line: link.line,
                            preview: link.preview.clone(),
                            unlinked: false,
                        },
                    ));
                }
            }
            rows.sort_by(|l, r| {
                l.2.title
                    .to_lowercase()
                    .cmp(&r.2.title.to_lowercase())
                    .then(l.2.line.cmp(&r.2.line))
                    .then(l.0.cmp(&r.0))
                    .then(l.1.cmp(&r.1))
            });
            backlinks.extend(rows.into_iter().map(|(_, _, result)| result));
        }
        let linked: HashSet<PathBuf> = backlinks.iter().map(|r| r.path.clone()).collect();
        let ordered: Vec<_> = notes
            .iter()
            .filter(|(_, _, _, parent, _)| parent.parent() == owner)
            .map(|(note, name, order, _, _)| (order.0, note, name))
            .collect();
        backlinks.extend(Vec::<KnowledgeBacklink>::from(UnlinkedMentions {
            canonical_path: canonical_path.as_path(),
            limit: 32,
            linked: &linked,
            target_note,
            target_name,
            ordered: &ordered,
        }));
    }
    let references = backlinks
        .into_iter()
        .map(|r| KnowledgeReference {
            title: r.title,
            path: r.path.to_string_lossy().into_owned(),
            line: r.line,
            preview: r.preview,
            unlinked: r.unlinked,
        })
        .collect();
    commands.trigger(NoteGraphResolved {
        entity: req.entity,
        path: req.path.clone(),
        links: req.links.clone(),
        references,
    });
}

fn prepare_vault_rename(
    trigger: On<PrepareVaultRename>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let request = trigger.event();
    let root = request.root.clone();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = RawSnapshot::try_from(root.as_path()).map_err(|error| error.to_string());
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.entity(entity).insert((
        VaultRenamePaths {
            old: request.old.clone(),
            new: request.new.clone(),
        },
        VaultRenameSourceTask(task),
    ));
}

fn drain_rename_sources(
    mut sources: Query<(Entity, &mut VaultRenameSourceTask, Option<&OperationState>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut source, state) in &mut sources {
        let Some(result) = poll.poll(&mut source.0) else {
            continue;
        };
        commands.entity(entity).remove::<VaultRenameSourceTask>();
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            commands.entity(entity).remove::<VaultRenamePaths>();
            continue;
        }
        match result {
            Ok(snapshot) => {
                commands.entity(entity).insert(KnowledgeIndex::default());
                commands.trigger(MaterializeKnowledge { entity, snapshot });
            }
            Err(error) => {
                commands.entity(entity).remove::<VaultRenamePaths>();
                commands.trigger(VaultRenamePrepared {
                    entity,
                    result: Err(error),
                });
            }
        }
    }
}

fn on_rename_ready(
    trigger: On<KnowledgeReady>,
    renames: Query<(&VaultRenamePaths, Option<&OperationState>)>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok((paths, state)) = renames.get(entity) else {
        return;
    };
    if state
        .is_some_and(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    {
        commands.entity(entity).remove::<VaultRenamePaths>();
        commands.trigger(RetireKnowledge { entity });
        return;
    }
    commands.trigger(PrepareKnowledgeRename {
        entity,
        old: paths.old.clone(),
        new: paths.new.clone(),
    });
}

fn on_rename_prepared(
    trigger: On<KnowledgeRenamePrepared>,
    renames: Query<(), With<VaultRenamePaths>>,
    mut commands: Commands,
) {
    if !renames.contains(trigger.entity) {
        return;
    }
    commands.trigger(VaultRenamePrepared {
        entity: trigger.entity,
        result: Ok(()),
    });
}

fn apply_vault_rename(trigger: On<ApplyVaultRename>, mut commands: Commands) {
    let request = trigger.event();
    commands.trigger(ApplyKnowledgeRename {
        entity: trigger.event_target(),
        old: request.old.clone(),
        new: request.new.clone(),
    });
}

fn on_rename_complete(
    trigger: On<KnowledgeRenameComplete>,
    renames: Query<(), With<VaultRenamePaths>>,
    mut commands: Commands,
) {
    if !renames.contains(trigger.entity) {
        return;
    }
    commands.entity(trigger.entity).remove::<VaultRenamePaths>();
    commands.trigger(VaultRenameCompleted {
        entity: trigger.entity,
        result: trigger.result.clone(),
    });
}

fn cancel_vault_rename(trigger: On<CancelVaultRename>, mut commands: Commands) {
    let entity = trigger.event_target();
    commands
        .entity(entity)
        .remove::<(VaultRenameSourceTask, VaultRenamePaths)>();
    commands.trigger(RetireKnowledge { entity });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::KnowledgeGraphPlugin;

    #[derive(Resource, Default)]
    struct BridgeResults {
        prepared: Vec<Result<(), String>>,
        completed: Vec<Result<(), String>>,
        completions: Vec<Vec<(String, String)>>,
    }

    fn record_prepared(trigger: On<VaultRenamePrepared>, mut results: ResMut<BridgeResults>) {
        results.prepared.push(trigger.event().result.clone());
    }

    fn record_completed(trigger: On<VaultRenameCompleted>, mut results: ResMut<BridgeResults>) {
        results.completed.push(trigger.event().result.clone());
    }

    fn record_completions(
        trigger: On<KnowledgeCompletionResponse>,
        mut results: ResMut<BridgeResults>,
    ) {
        results.completions.push(trigger.event().entries.clone());
    }

    #[test]
    fn vault_rename_bridge_rewrites_wikilinks_end_to_end() {
        let dir = vmux_test::TempDir::new("vmux-knowledge-bridge-rename").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let old = root.join("alpha.md");
        let new = root.join("renamed.md");
        fs::write(&old, "# Alpha\n").unwrap();
        fs::write(root.join("source.md"), "See [[Alpha|the note]].\n").unwrap();

        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            KnowledgeGraphPlugin,
            KnowledgeBridgePlugin,
        ))
        .init_resource::<BridgeResults>()
        .add_observer(record_prepared)
        .add_observer(record_completed);

        let op = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(PrepareVaultRename {
            entity: op,
            root: root.clone(),
            old: old.clone(),
            new: new.clone(),
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.world().resource::<BridgeResults>().prepared.is_empty() {
            assert!(Instant::now() < deadline, "prepare timed out");
            app.update();
            thread::yield_now();
        }
        assert_eq!(
            app.world().resource::<BridgeResults>().prepared,
            vec![Ok(())]
        );

        fs::rename(&old, &new).unwrap();
        app.world_mut().trigger(ApplyVaultRename {
            entity: op,
            old,
            new,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.world().resource::<BridgeResults>().completed.is_empty() {
            assert!(Instant::now() < deadline, "apply timed out");
            app.update();
            thread::yield_now();
        }
        assert_eq!(
            app.world().resource::<BridgeResults>().completed,
            vec![Ok(())]
        );
        assert_eq!(
            fs::read_to_string(root.join("source.md")).unwrap(),
            "See [[renamed|the note]].\n"
        );
    }

    #[test]
    fn live_vault_sync_and_wiki_completion_bridge_serve_entries() {
        let dir = vmux_test::TempDir::new("vmux-knowledge-bridge-complete").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let note = root.join("roadmap.md");
        fs::write(&note, "# Roadmap\n").unwrap();

        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            KnowledgeGraphPlugin,
            KnowledgeBridgePlugin,
        ))
        .init_resource::<BridgeResults>()
        .add_observer(record_completions);

        let owner = app
            .world_mut()
            .spawn((KnowledgeIndex::default(), LiveKnowledge))
            .id();
        let snapshot = RawSnapshot::try_from(root.as_path()).unwrap();
        app.world_mut().trigger(MaterializeKnowledge {
            entity: owner,
            snapshot,
        });
        app.update();
        let live = app
            .world_mut()
            .query::<&LiveKnowledgeVault>()
            .single(app.world())
            .unwrap()
            .clone();
        assert!(live.loaded);
        assert_eq!(live.root, root);

        let page = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(KnowledgeCompletionRequest {
            entity: page,
            path: note,
            prefix: "road".into(),
            limit: 10,
            replace_from_col: 0,
            line: 0,
        });
        app.update();
        let completions = &app.world().resource::<BridgeResults>().completions;
        assert_eq!(completions.len(), 1);
        assert_eq!(completions[0][0].0, "Roadmap");
    }
}
