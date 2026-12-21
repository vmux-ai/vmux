use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;
use vmux_markdown::LinkSyntax;
use vmux_path::PathIdentity;

use super::KnowledgeResolvedLink;
use super::model::{
    Anchor, AnchorLookup, KnowledgeIndex, KnowledgeNote, KnowledgeReady, LinkTarget, LiveKnowledge,
    Lookup, MaterializeKnowledge, NoteLink, NoteRoot, NoteText, PublishKnowledge, RebuildKnowledge,
    ResolveKnowledge, RetireKnowledge,
};
use crate::markdown::{LinkText, VaultLinkPath};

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
    let mut files = std::mem::take(&mut request.snapshot.files);
    files.sort_by_key(|file| NoteRoot(&request.snapshot.root).relative(&file.path));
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
        let (note, title, anchors, links) = NoteRoot(&request.snapshot.root).capture(file);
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
        for key in NoteRoot::note_keys(note, name.as_str()) {
            lookup.keys.entry(key).or_default().push(entity);
        }
    }
    commands.entity(trigger.entity).insert(lookup);
    commands.trigger(ResolveKnowledge {
        entity: trigger.entity,
    });
}

#[derive(SystemParam)]
pub(crate) struct KnowledgeResolver<'w, 's> {
    pub(super) indexes: Query<'w, 's, (Entity, &'static KnowledgeIndex), With<LiveKnowledge>>,
    pub(super) roots: Query<'w, 's, &'static KnowledgeIndex>,
    lookups: Query<'w, 's, &'static Lookup>,
    pub(crate) notes: Query<
        'w,
        's,
        (
            Entity,
            &'static KnowledgeNote,
            &'static Name,
            &'static Order,
            &'static ChildOf,
        ),
    >,
    anchors: Query<'w, 's, &'static Anchor>,
    children: Query<'w, 's, &'static Children>,
}

impl KnowledgeResolver<'_, '_> {
    pub(super) fn note_entity(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        target: &str,
    ) -> Option<Entity> {
        let source = std::path::PathBuf::from(PathIdentity::resolve(source));
        self.note_entity_canonical(owner, &source, syntax, target)
    }

    fn note_entity_canonical(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        target: &str,
    ) -> Option<Entity> {
        let lookup = self.lookups.get(owner).ok()?;
        if target.trim().is_empty() {
            return lookup.paths.get(source).copied();
        }
        if syntax == LinkSyntax::Markdown {
            let root = self.roots.get(owner).ok()?.root.as_path();
            for candidate in VaultLinkPath::new(root, source).markdown_candidates(target) {
                if let Some(entity) = lookup.paths.get(&candidate).copied() {
                    return Some(entity);
                }
            }
            return None;
        }
        let candidates = lookup.keys.get(&NoteText(target).normalized())?;
        let mut found = None;
        for entity in candidates {
            let Ok((_, note, _, _, parent)) = self.notes.get(*entity) else {
                continue;
            };
            if parent.parent() != owner {
                continue;
            }
            let score = (
                note.path.parent() != source.parent(),
                note.relative.matches('/').count(),
                note.relative.len(),
            );
            if found.is_none_or(|(_, previous)| score < previous) {
                found = Some((*entity, score));
            }
        }
        found.map(|(entity, _)| entity)
    }

    pub(crate) fn resolve_link(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        let Some(entity) = self.note_entity(owner, source, syntax, note) else {
            let path = self
                .roots
                .get(owner)
                .ok()
                .and_then(|index| {
                    VaultLinkPath::new(&index.root, source).safe_candidate(syntax, note)
                })
                .unwrap_or_default();
            return KnowledgeResolvedLink {
                path,
                title: LinkText(note).fallback_title(syntax),
                line: None,
                exists: false,
            };
        };
        let (_, target, name, _, _) = self.notes.get(entity).unwrap();
        let line = anchor.and_then(|anchor| {
            let children = self.children.get(entity).ok()?;
            AnchorLookup(anchor).match_line(
                children
                    .iter()
                    .filter_map(|child| self.anchors.get(child).ok()),
            )
        });
        KnowledgeResolvedLink {
            path: target.path.clone(),
            title: name.as_str().to_string(),
            line,
            exists: true,
        }
    }
}

fn resolve_links(
    trigger: On<ResolveKnowledge>,
    resolver: KnowledgeResolver,
    links: Query<(Entity, &NoteLink, &ChildOf)>,
    mut commands: Commands,
) {
    for (entity, link, source) in &links {
        let Ok((_, note, _, _, owner)) = resolver.notes.get(source.parent()) else {
            continue;
        };
        if owner.parent() == trigger.entity {
            match resolver.note_entity_canonical(
                trigger.entity,
                &note.path,
                link.link.syntax,
                &link.link.note,
            ) {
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
