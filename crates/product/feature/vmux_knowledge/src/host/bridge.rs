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
use vmux_ecs::{JobWake, OperationState, TaskPoll};
use vmux_markdown::{DocumentLink, LinkSyntax};

use crate::storage::VaultNoteOpener;
use crate::{
    ApplyKnowledgeRename, KnowledgeGraph, KnowledgeIndex, KnowledgeReady, KnowledgeRenameComplete,
    KnowledgeRenamePlugin, KnowledgeRenamePrepared, KnowledgeVault, LiveKnowledge,
    MaterializeKnowledge, PrepareKnowledgeRename, RawSnapshot, RetireKnowledge,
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
    let root = KnowledgeVault::user().root;
    match VaultNoteOpener(&root).open_or_create(&request.path, &request.title) {
        Ok(Some(path)) => {
            commands.trigger(KnowledgeNoteCreated {
                entity,
                result: Ok(path),
                line: request.line,
            });
        }
        Ok(None) => {}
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
    graph: KnowledgeGraph,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Some((owner, index)) = graph.index() else {
        return;
    };
    if !index.loaded || !request.path.starts_with(&index.root) {
        return;
    }
    let entries = graph.completions(owner, &request.prefix, request.limit);
    commands.trigger(KnowledgeCompletionResponse {
        entity: trigger.event_target(),
        entries,
        replace_from_col: request.replace_from_col,
        line: request.line,
    });
}

fn resolve_note(
    trigger: On<ResolveNoteGraphRequest>,
    graph: KnowledgeGraph,
    mut commands: Commands,
) {
    let request = trigger.event();
    let (links, references) = graph
        .index()
        .filter(|(_, index)| index.loaded && request.path.starts_with(&index.root))
        .map(|(owner, _)| {
            let links = request
                .links
                .iter()
                .map(|(wiki, target)| {
                    let syntax = if *wiki {
                        LinkSyntax::Wiki
                    } else {
                        LinkSyntax::Markdown
                    };
                    let (note, anchor) = DocumentLink::split_target(target);
                    let resolved =
                        graph.resolve_link(owner, &request.path, syntax, &note, anchor.as_deref());
                    (
                        resolved.path,
                        resolved.title,
                        resolved.line,
                        resolved.exists,
                    )
                })
                .collect();
            let mut references = graph.backlinks(owner, &request.path);
            let linked = references
                .iter()
                .map(|reference| reference.path.clone())
                .collect::<HashSet<_>>();
            references.extend(graph.unlinked_mentions_excluding(owner, &request.path, 32, &linked));
            let references = references
                .into_iter()
                .map(|reference| KnowledgeReference {
                    title: reference.title,
                    path: reference.path.to_string_lossy().into_owned(),
                    line: reference.line,
                    preview: reference.preview,
                    unlinked: reference.unlinked,
                })
                .collect();
            (links, references)
        })
        .unwrap_or_default();
    commands.trigger(NoteGraphResolved {
        entity: trigger.event_target(),
        path: request.path.clone(),
        links,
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
        let result = RawSnapshot::capture(&root).map_err(|error| error.to_string());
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
        let dir = vmux_test::TestTempDir::new("vmux-knowledge-bridge-rename").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let old = root.join("alpha.md");
        let new = root.join("renamed.md");
        std::fs::write(&old, "# Alpha\n").unwrap();
        std::fs::write(root.join("source.md"), "See [[Alpha|the note]].\n").unwrap();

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
            std::thread::yield_now();
        }
        assert_eq!(
            app.world().resource::<BridgeResults>().prepared,
            vec![Ok(())]
        );

        std::fs::rename(&old, &new).unwrap();
        app.world_mut().trigger(ApplyVaultRename {
            entity: op,
            old,
            new,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.world().resource::<BridgeResults>().completed.is_empty() {
            assert!(Instant::now() < deadline, "apply timed out");
            app.update();
            std::thread::yield_now();
        }
        assert_eq!(
            app.world().resource::<BridgeResults>().completed,
            vec![Ok(())]
        );
        assert_eq!(
            std::fs::read_to_string(root.join("source.md")).unwrap(),
            "See [[renamed|the note]].\n"
        );
    }

    #[test]
    fn live_vault_sync_and_wiki_completion_bridge_serve_entries() {
        let dir = vmux_test::TestTempDir::new("vmux-knowledge-bridge-complete").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let note = root.join("roadmap.md");
        std::fs::write(&note, "# Roadmap\n").unwrap();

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
        let snapshot = RawSnapshot::capture(&root).unwrap();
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
