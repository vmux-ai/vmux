use std::collections::HashSet;
use std::path::{Component as PathComponent, Path, PathBuf};
use std::result::Result;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{JobWake, OperationState, Order, TaskPoll};
use vmux_markdown::{DocumentLink, LinkSyntax};
use vmux_path::PathIdentity;

use crate::KnowledgeIndex;
use crate::graph::{KnowledgeNote, LinkTarget as NoteLinkTarget, NoteLink};
use crate::platform::NoteRewriteApplied;

#[cfg(test)]
mod tests;

pub struct KnowledgeRenamePlugin;

impl Plugin for KnowledgeRenamePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(prepare).add_observer(apply).add_systems(
            Update,
            (
                poll.run_if(any_with_component::<RewriteTask>),
                start.run_if(any_with_component::<ApplyingRename>),
                finish.run_if(any_with_component::<ApplyingRename>),
            )
                .chain(),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<crate::KnowledgeGraphPlugin>(),
            "KnowledgeRenamePlugin requires KnowledgeGraphPlugin"
        );
    }
}

#[derive(EntityEvent)]
pub struct PrepareKnowledgeRename {
    pub entity: Entity,
    pub old: PathBuf,
    pub new: PathBuf,
}

#[derive(EntityEvent)]
pub struct KnowledgeRenamePrepared {
    pub entity: Entity,
}

#[derive(EntityEvent)]
pub struct ApplyKnowledgeRename {
    pub entity: Entity,
    pub old: PathBuf,
    pub new: PathBuf,
}

#[derive(EntityEvent)]
pub struct KnowledgeRenameComplete {
    pub entity: Entity,
    pub result: Result<(), String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Replacement {
    start: usize,
    end: usize,
    text: String,
    expected: String,
}

struct LinkReplacement<'a> {
    link: &'a DocumentLink,
    root: &'a Path,
    new_source: &'a Path,
    destination: &'a Path,
    source: &'a str,
    post_paths: &'a HashSet<PathBuf>,
}

impl From<LinkReplacement<'_>> for Option<Replacement> {
    fn from(input: LinkReplacement<'_>) -> Self {
        let link = input.link;
        match link.syntax {
            LinkSyntax::Wiki => {
                let mut relative = input
                    .destination
                    .strip_prefix(input.root)
                    .unwrap_or(input.destination)
                    .to_path_buf();
                relative.set_extension("");
                let note = relative.to_string_lossy().replace('\\', "/");
                let mut text = String::new();
                if link.embed {
                    text.push('!');
                }
                text.push_str("[[");
                text.push_str(&note);
                if let Some(anchor) = &link.anchor {
                    text.push('#');
                    text.push_str(anchor);
                }
                if let Some(label) = &link.label {
                    text.push('|');
                    text.push_str(label);
                }
                text.push_str("]]");
                let expected = input.source.get(link.start..link.end)?.to_string();
                (expected != text).then_some(Replacement {
                    start: link.start,
                    end: link.end,
                    text,
                    expected,
                })
            }
            LinkSyntax::Markdown => {
                let expected = input
                    .source
                    .get(link.destination_start..link.destination_end)?;
                if link.destination_start >= link.destination_end {
                    return None;
                }
                let from_dir = input.new_source.parent().unwrap_or(input.root);
                let mut relative = PathBuf::from(RelativeTargetPath(from_dir, input.destination));
                if Path::new(&link.note).extension().is_none()
                    && input
                        .destination
                        .file_stem()
                        .is_some_and(|s| Path::new(s).extension().is_none())
                    && !bool::from(ExtensionlessCollision(input.destination, input.post_paths))
                {
                    relative.set_extension("");
                }
                let mut rendered = relative.to_string_lossy().replace('\\', "/");
                if link.note.starts_with("./") && !rendered.starts_with("../") {
                    rendered = format!("./{rendered}");
                }
                if !(link.destination_start > 0
                    && input.source.as_bytes().get(link.destination_start - 1) == Some(&b'<'))
                {
                    rendered = rendered.replace(' ', "%20");
                }
                if let Some(anchor) = &link.anchor {
                    rendered.push('#');
                    rendered.push_str(anchor);
                }
                (expected != rendered).then_some(Replacement {
                    start: link.destination_start,
                    end: link.destination_end,
                    text: rendered,
                    expected: expected.to_string(),
                })
            }
        }
    }
}

struct ExtensionlessCollision<'a>(&'a Path, &'a HashSet<PathBuf>);

impl From<ExtensionlessCollision<'_>> for bool {
    fn from(ExtensionlessCollision(destination, post_paths): ExtensionlessCollision<'_>) -> Self {
        let Some(ext) = destination.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        for candidate in ["md", "markdown", "mdx"] {
            if candidate.eq_ignore_ascii_case(ext) {
                break;
            }
            let mut shadowed = destination.to_path_buf();
            shadowed.set_extension(candidate);
            if post_paths.contains(&shadowed) {
                return true;
            }
        }
        false
    }
}

struct RelativeTargetPath<'a>(&'a Path, &'a Path);

impl From<RelativeTargetPath<'_>> for PathBuf {
    fn from(RelativeTargetPath(from_dir, destination): RelativeTargetPath<'_>) -> Self {
        let from_parts: Vec<_> = from_dir.components().collect();
        let to_parts: Vec<_> = destination.components().collect();
        let mut common = 0;
        while common < from_parts.len()
            && common < to_parts.len()
            && from_parts[common] == to_parts[common]
        {
            common += 1;
        }
        let mut relative = Self::new();
        for _ in common..from_parts.len() {
            relative.push(PathComponent::ParentDir);
        }
        for part in &to_parts[common..] {
            relative.push(part);
        }
        relative
    }
}

#[derive(Component, Clone)]
struct NotePatch {
    source: PathBuf,
    replacements: Vec<Replacement>,
}

#[derive(Component)]
struct RewriteSource(PathBuf);

#[derive(Component)]
struct ApplyingRename;

#[derive(Component)]
struct RewriteFailed(String);

#[derive(Component)]
struct RewriteDone;

#[derive(Component)]
struct RewriteTask(Task<Result<(), String>>);

fn prepare(
    trigger: On<PrepareKnowledgeRename>,
    roots: Query<&KnowledgeIndex>,
    notes: Query<(Entity, &KnowledgeNote, &ChildOf)>,
    children: Query<&Children>,
    links: Query<(&NoteLink, &Order, Option<&NoteLinkTarget>)>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok(index) = roots.get(request.entity) else {
        return;
    };
    let root = index.root.as_path();
    let old = PathBuf::from(PathIdentity::resolve(&request.old));
    let new = PathBuf::from(PathIdentity::resolve(&request.new));
    commands.entity(request.entity).remove::<RewriteFailed>();
    let mut post_paths = HashSet::new();
    for (entity, note, parent) in &notes {
        if parent.parent() != request.entity {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(NotePatch, RewriteSource, RewriteDone)>();
        let relocated = match note.path.strip_prefix(&old) {
            Ok(suffix) => new.join(suffix),
            Err(_) => note.path.clone(),
        };
        post_paths.insert(relocated);
    }
    for (entity, source, parent) in &notes {
        if parent.parent() != request.entity {
            continue;
        }
        let mut replacements = Vec::new();
        let mut seen_spans = HashSet::new();
        let Ok(note_children) = children.get(entity) else {
            continue;
        };
        let source_moved = source.path.starts_with(&old);
        let new_source = match source.path.strip_prefix(&old) {
            Ok(suffix) => new.join(suffix),
            Err(_) => source.path.clone(),
        };
        for link_entity in note_children.iter() {
            let Ok((link, order, target)) = links.get(link_entity) else {
                continue;
            };
            let Some(target) = target else { continue };
            let target = target.0;
            let Ok((_, target, _)) = notes.get(target) else {
                continue;
            };
            let target_moved = target.path.starts_with(&old);
            let affects_relative = source_moved && link.link.syntax == LinkSyntax::Markdown;
            if !target_moved && !affects_relative {
                continue;
            }
            if link.link.note.is_empty() && source_moved {
                continue;
            }
            let destination = match target.path.strip_prefix(&old) {
                Ok(suffix) => new.join(suffix),
                Err(_) => target.path.clone(),
            };
            if let Some(replacement) = Option::<Replacement>::from(LinkReplacement {
                link: &link.link,
                root,
                new_source: &new_source,
                destination: &destination,
                source: &source.text,
                post_paths: &post_paths,
            }) && seen_spans.insert((replacement.start, replacement.end))
            {
                replacements.push((order.0, replacement));
            }
        }
        replacements.sort_by_key(|(order, _)| *order);
        if !replacements.is_empty() {
            let replacements = replacements
                .into_iter()
                .map(|(_, replacement)| replacement)
                .collect();
            commands.entity(entity).insert(NotePatch {
                source: source.path.clone(),
                replacements,
            });
        }
    }
    commands.trigger(KnowledgeRenamePrepared {
        entity: request.entity,
    });
}

fn apply(
    trigger: On<ApplyKnowledgeRename>,
    patches: Query<(Entity, &NotePatch, &ChildOf)>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let old = PathBuf::from(PathIdentity::resolve(&request.old));
    let new = PathBuf::from(PathIdentity::resolve(&request.new));
    for (entity, patch, parent) in &patches {
        if parent.parent() != request.entity {
            continue;
        }
        let source = match patch.source.strip_prefix(&old) {
            Ok(suffix) => new.join(suffix),
            Err(_) => patch.source.clone(),
        };
        commands.entity(entity).insert(RewriteSource(source));
    }
    commands.entity(request.entity).insert(ApplyingRename);
}

fn poll(
    mut tasks: Query<(Entity, &mut RewriteTask, &ChildOf)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task, owner) in &mut tasks {
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<RewriteTask>()
            .insert(RewriteDone);
        if let Err(error) = result {
            commands.entity(owner.parent()).insert(RewriteFailed(error));
        }
    }
}

fn start(
    scopes: Query<
        (Entity, Option<&OperationState>),
        (With<ApplyingRename>, Without<RewriteFailed>),
    >,
    tasks: Query<&ChildOf, With<RewriteTask>>,
    patches: Query<
        (Entity, &NotePatch, &RewriteSource, &Order, &ChildOf),
        (Without<RewriteDone>, Without<RewriteTask>),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (scope, state) in &scopes {
        if tasks.iter().any(|parent| parent.parent() == scope) {
            continue;
        }
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            commands
                .entity(scope)
                .insert(RewriteFailed("Knowledge rename canceled".to_string()));
            continue;
        }
        let mut next = None;
        for (entity, patch, source, order, parent) in &patches {
            if parent.parent() == scope && next.is_none_or(|(_, _, _, previous)| order.0 < previous)
            {
                next = Some((entity, patch, source, order.0));
            }
        }
        let Some((entity, patch, source, _)) = next else {
            continue;
        };
        let patch = patch.clone();
        let source = source.0.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let replacements: Vec<(usize, usize, &str, &str)> = patch
                .replacements
                .iter()
                .map(|r| (r.start, r.end, r.expected.as_str(), r.text.as_str()))
                .collect();
            let result = NoteRewriteApplied::try_from((source.as_path(), replacements.as_slice()))
                .map(|_| ())
                .map_err(|error| error.to_string());
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        commands.entity(entity).insert(RewriteTask(task));
    }
}

fn finish(
    scopes: Query<(Entity, Option<&RewriteFailed>), With<ApplyingRename>>,
    tasks: Query<&ChildOf, With<RewriteTask>>,
    patches: Query<&ChildOf, (With<NotePatch>, Without<RewriteDone>)>,
    mut commands: Commands,
) {
    for (entity, failure) in &scopes {
        if tasks.iter().any(|parent| parent.parent() == entity) {
            continue;
        }
        if failure.is_none() && patches.iter().any(|parent| parent.parent() == entity) {
            continue;
        }
        let result = match failure {
            Some(error) => Err(error.0.clone()),
            None => Ok(()),
        };
        commands.entity(entity).remove::<ApplyingRename>();
        commands.trigger(KnowledgeRenameComplete { entity, result });
    }
}
