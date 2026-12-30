use std::mem;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_markdown::LinkSyntax;
use vmux_path::PathIdentity;

use super::KnowledgeResolvedLink;
use super::model::{
    Anchor, AnchorLine, CapturedNote, KnowledgeIndex, KnowledgeNote, KnowledgeReady, LinkTarget,
    Lookup, MaterializeKnowledge, NoteKeys, NoteLink, NoteText, PublishKnowledge, RebuildKnowledge,
    RelativeNotePath, ResolveKnowledge, RetireKnowledge,
};
use crate::markdown::{FallbackLinkTitle, MarkdownLinkCandidates, SafeLinkCandidate};

pub(super) struct KnowledgeIndexPlugin;

impl Plugin for KnowledgeIndexPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(materialize)
            .add_observer(rebuild)
            .add_observer(resolve_links)
            .add_observer(publish)
            .add_observer(retire);
    }
}

fn materialize(
    mut trigger: On<MaterializeKnowledge>,
    mut indexes: Query<&mut KnowledgeIndex>,
    notes: Query<(Entity, &KnowledgeNote, &ChildOf)>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    let request = trigger.event_mut();
    let Ok(mut index) = indexes.get_mut(request.entity) else {
        return;
    };
    index.root.clone_from(&request.snapshot.root);
    let mut files = mem::take(&mut request.snapshot.files);
    files.sort_by_key(|file| String::from(RelativeNotePath(&request.snapshot.root, &file.path)));
    for (entity, note, owner) in &notes {
        if owner.parent() == request.entity && !files.iter().any(|file| file.path == note.path) {
            commands.entity(entity).despawn();
        }
    }
    for (order, file) in files.into_iter().enumerate() {
        let mut existing = None;
        for (entity, note, owner) in &notes {
            if owner.parent() == request.entity && note.path == file.path {
                existing = Some(entity);
                break;
            }
        }
        let (note, title, anchors, links) =
            <(KnowledgeNote, Name, Vec<Anchor>, Vec<NoteLink>)>::from(CapturedNote(
                request.snapshot.root.as_path(),
                file,
            ));
        let entity = match existing {
            Some(entity) => {
                if let Ok(children) = children.get(entity) {
                    for child in children.iter() {
                        commands.entity(child).despawn();
                    }
                }
                commands
                    .entity(entity)
                    .insert((note, title, Order(order as u32)));
                entity
            }
            None => commands
                .spawn((note, title, Order(order as u32), ChildOf(request.entity)))
                .id(),
        };
        for anchor in anchors {
            commands.spawn((anchor, ChildOf(entity)));
        }
        for (order, link) in links.into_iter().enumerate() {
            commands.spawn((link, Order(order as u32), ChildOf(entity)));
        }
    }
    commands.trigger(RebuildKnowledge {
        entity: request.entity,
    });
}

fn rebuild(
    trigger: On<RebuildKnowledge>,
    notes: Query<(Entity, &KnowledgeNote, &Name, &Order, &ChildOf)>,
    mut commands: Commands,
) {
    let mut ordered = Vec::new();
    for (entity, note, name, order, owner) in &notes {
        if owner.parent() == trigger.entity {
            ordered.push((order.0, entity, note, name));
        }
    }
    ordered.sort_by_key(|(order, _, _, _)| *order);
    let mut lookup = Lookup::default();
    for (_, entity, note, name) in ordered {
        lookup.paths.insert(note.path.clone(), entity);
        for key in Vec::<String>::from(NoteKeys(note, name.as_str())) {
            lookup.keys.entry(key).or_default().push((
                entity,
                note.path.clone(),
                note.relative.clone(),
            ));
        }
    }
    commands.entity(trigger.entity).insert(lookup);
    commands.trigger(ResolveKnowledge {
        entity: trigger.entity,
    });
}

#[derive(Clone, Copy)]
pub(crate) struct ResolvedNoteEntity(pub(crate) Option<Entity>);

impl From<(&KnowledgeIndex, &Lookup, &Path, LinkSyntax, &str)> for ResolvedNoteEntity {
    fn from(
        (index, lookup, source, syntax, target): (
            &KnowledgeIndex,
            &Lookup,
            &Path,
            LinkSyntax,
            &str,
        ),
    ) -> Self {
        let canonical = PathBuf::from(PathIdentity::resolve(source));
        if target.trim().is_empty() {
            return Self(lookup.paths.get(&canonical).copied());
        }
        if syntax == LinkSyntax::Markdown {
            for candidate in Vec::<PathBuf>::from(MarkdownLinkCandidates {
                root: index.root.as_path(),
                source: &canonical,
                target,
            }) {
                if let Some(entity) = lookup.paths.get(&candidate).copied() {
                    return Self(Some(entity));
                }
            }
            return Self(None);
        }
        let Some(candidates) = lookup.keys.get(&String::from(NoteText(target))) else {
            return Self(None);
        };
        let mut found = None;
        for (entity, path, relative) in candidates {
            let score = (
                path.parent() != canonical.parent(),
                relative.matches('/').count(),
                relative.len(),
            );
            if found.is_none_or(|(_, previous)| score < previous) {
                found = Some((*entity, score));
            }
        }
        Self(found.map(|(entity, _)| entity))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MissingLinkResolution<'a>(
    pub(crate) Option<&'a KnowledgeIndex>,
    pub(crate) &'a Path,
    pub(crate) LinkSyntax,
    pub(crate) &'a str,
);

impl From<MissingLinkResolution<'_>> for KnowledgeResolvedLink {
    fn from(MissingLinkResolution(index, source, syntax, note): MissingLinkResolution<'_>) -> Self {
        let canonical = PathBuf::from(PathIdentity::resolve(source));
        let path = index
            .and_then(|index| {
                Option::<PathBuf>::from(SafeLinkCandidate(
                    index.root.as_path(),
                    canonical.as_path(),
                    syntax,
                    note,
                ))
            })
            .unwrap_or_default();
        Self {
            path,
            title: String::from(FallbackLinkTitle(syntax, note)),
            line: None,
            exists: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MatchedAnchorLine(pub(crate) Option<u32>);

impl<'a> From<(Option<&str>, Vec<&'a Anchor>)> for MatchedAnchorLine {
    fn from((anchor, anchors): (Option<&str>, Vec<&'a Anchor>)) -> Self {
        Self(anchor.and_then(|anchor| AnchorLine::from((anchor, anchors.as_slice())).0))
    }
}

fn resolve_links(
    trigger: On<ResolveKnowledge>,
    roots: Query<(&KnowledgeIndex, &Lookup)>,
    notes: Query<(&KnowledgeNote, &ChildOf)>,
    links: Query<(Entity, &NoteLink, &ChildOf)>,
    mut commands: Commands,
) {
    let Ok((index, lookup)) = roots.get(trigger.entity) else {
        commands.trigger(PublishKnowledge {
            entity: trigger.entity,
        });
        return;
    };
    for (entity, link, source) in &links {
        let Ok((note, owner)) = notes.get(source.parent()) else {
            continue;
        };
        if owner.parent() == trigger.entity {
            match ResolvedNoteEntity::from((
                index,
                lookup,
                note.path.as_path(),
                link.link.syntax,
                link.link.note.as_str(),
            ))
            .0
            {
                Some(target) => {
                    commands.entity(entity).insert(LinkTarget(target));
                }
                None => {
                    commands.entity(entity).remove::<LinkTarget>();
                }
            }
        }
    }
    commands.trigger(PublishKnowledge {
        entity: trigger.entity,
    });
}

fn publish(
    trigger: On<PublishKnowledge>,
    mut indexes: Query<&mut KnowledgeIndex>,
    mut commands: Commands,
) {
    if let Ok(mut index) = indexes.get_mut(trigger.entity) {
        index.loaded = true;
        index.revision = index.revision.wrapping_add(1);
    }
    commands.trigger(KnowledgeReady {
        entity: trigger.entity,
    });
}

fn retire(
    trigger: On<RetireKnowledge>,
    notes: Query<(Entity, &ChildOf), With<KnowledgeNote>>,
    mut commands: Commands,
) {
    for (entity, parent) in &notes {
        if parent.parent() == trigger.entity {
            commands.entity(entity).despawn();
        }
    }
    commands
        .entity(trigger.entity)
        .remove::<(KnowledgeIndex, Lookup)>();
}
