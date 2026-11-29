use std::collections::{HashMap, HashSet};
use std::path::{Component as PathComponent, Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;
use vmux_ecs::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};
use vmux_markdown::{DocumentLink, LinkSyntax, MarkdownDocument, MarkdownParser};
use vmux_path::PathIdentity;

use crate::{RawNote, RawSnapshot};

pub struct KnowledgeGraphPlugin;

impl Plugin for KnowledgeGraphPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(materialize)
            .add_observer(rebuild)
            .add_observer(resolve_links)
            .add_observer(publish)
            .add_observer(retire);
    }
}

#[derive(Component, Default)]
pub struct KnowledgeIndex {
    root: PathBuf,
    loaded: bool,
    revision: u64,
}

impl KnowledgeIndex {
    pub fn loaded(&self) -> bool {
        self.loaded
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[derive(Component)]
pub struct LiveKnowledge;

#[derive(Component, Default)]
struct Lookup {
    keys: HashMap<String, Vec<Entity>>,
    paths: HashMap<PathBuf, Entity>,
}

#[derive(Component)]
pub(crate) struct KnowledgeNote {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
    aliases: Vec<String>,
    pub(crate) text: String,
    lowercase_text: String,
}

impl KnowledgeNote {
    fn capture(root: &Path, file: RawNote) -> (Self, Name, Vec<Anchor>, Vec<NoteLink>) {
        let document = MarkdownParser::parse_document(&file.text);
        let title = if !document.frontmatter.title.is_empty() {
            document.frontmatter.title.clone()
        } else if let Some(heading) = document.first_h1() {
            heading.to_string()
        } else {
            file.path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let anchors = Anchor::from_document(&document);
        let links = NoteLink::from_document(&document);
        let relative = Self::relative(root, &file.path);
        let lowercase_text = file.text.to_lowercase();
        (
            Self {
                path: file.path,
                relative,
                aliases: document.frontmatter.aliases,
                text: file.text,
                lowercase_text,
            },
            Name::new(title),
            anchors,
            links,
        )
    }

    pub(crate) fn normalized(value: &str) -> String {
        let value = value.trim();
        let value = [".markdown", ".mdx", ".md"]
            .into_iter()
            .find_map(|extension| value.strip_suffix(extension))
            .unwrap_or(value);
        value
            .replace('\\', "/")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }

    pub(crate) fn relative(root: &Path, path: &Path) -> String {
        let mut relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        relative.set_extension("");
        relative.to_string_lossy().replace('\\', "/")
    }

    fn keys(&self, title: &str) -> Vec<String> {
        let mut values = vec![self.relative.clone(), title.to_string()];
        if let Some(stem) = self.path.file_stem() {
            values.push(stem.to_string_lossy().into_owned());
        }
        values.extend(self.aliases.clone());
        let mut keys = Vec::new();
        for value in values {
            let key = Self::normalized(&value);
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    fn contains_term(line: &str, term: &str) -> bool {
        let line = line.to_lowercase();
        let term = term.to_lowercase();
        let mut offset = 0;
        while let Some(found) = line[offset..].find(&term) {
            let start = offset + found;
            let end = start + term.len();
            let left = line[..start].chars().next_back();
            let right = line[end..].chars().next();
            if left.is_none_or(|character| !character.is_alphanumeric())
                && right.is_none_or(|character| !character.is_alphanumeric())
            {
                return true;
            }
            offset = end;
        }
        false
    }
}

#[derive(Component)]
struct Anchor {
    key: String,
    slug: String,
    line: u32,
    block: bool,
}

impl Anchor {
    fn from_document(document: &MarkdownDocument) -> Vec<Self> {
        let mut anchors = Vec::new();
        let mut headings = HashSet::new();
        let mut blocks = HashSet::new();
        for heading in &document.headings {
            let key = KnowledgeNote::normalized(&heading.text);
            if !key.is_empty() && headings.insert(key.clone()) {
                anchors.push(Self {
                    key,
                    slug: heading.slug.clone(),
                    line: heading.line,
                    block: false,
                });
            }
        }
        for block in &document.block_anchors {
            let key = KnowledgeNote::normalized(&block.id);
            if !key.is_empty() && blocks.insert(key.clone()) {
                anchors.push(Self {
                    key,
                    slug: String::new(),
                    line: block.line,
                    block: true,
                });
            }
        }
        anchors
    }
}

#[derive(Component)]
pub(crate) struct NoteLink {
    pub(crate) link: DocumentLink,
    line: u32,
    preview: String,
}

impl NoteLink {
    fn from_document(document: &MarkdownDocument) -> Vec<Self> {
        let mut links = Vec::new();
        for link in document.internal_links() {
            let line = link.line;
            let preview = link.preview.clone();
            links.push(Self {
                link,
                line,
                preview,
            });
        }
        links
    }
}

#[derive(Component)]
#[relationship(relationship_target = IncomingLinks)]
pub(crate) struct LinkTarget(pub(crate) Entity);

#[derive(Component)]
#[relationship_target(relationship = LinkTarget)]
pub(crate) struct IncomingLinks(Vec<Entity>);

#[derive(EntityEvent)]
pub struct MaterializeKnowledge {
    pub entity: Entity,
    pub snapshot: RawSnapshot,
}

#[derive(EntityEvent)]
struct RebuildKnowledge {
    entity: Entity,
}

#[derive(EntityEvent)]
struct ResolveKnowledge {
    entity: Entity,
}

#[derive(EntityEvent)]
struct PublishKnowledge {
    entity: Entity,
}

#[derive(EntityEvent)]
pub struct RetireKnowledge {
    pub entity: Entity,
}

#[derive(EntityEvent)]
pub struct KnowledgeReady {
    pub entity: Entity,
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
    files.sort_by_key(|file| KnowledgeNote::relative(&request.snapshot.root, &file.path));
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
        let (note, title, anchors, links) = KnowledgeNote::capture(&request.snapshot.root, file);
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
        for key in note.keys(name.as_str()) {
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
    indexes: Query<'w, 's, (Entity, &'static KnowledgeIndex), With<LiveKnowledge>>,
    roots: Query<'w, 's, &'static KnowledgeIndex>,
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
    fn note_entity(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        target: &str,
    ) -> Option<Entity> {
        let source = PathIdentity::resolve(source).into_path_buf();
        self.note_entity_canonical(owner, &source, syntax, target)
    }

    fn note_entity_canonical(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        target: &str,
    ) -> Option<Entity> {
        if target.trim().is_empty() {
            return self
                .notes
                .iter()
                .find(|(_, note, _, _, parent)| parent.parent() == owner && note.path == source)
                .map(|(entity, _, _, _, _)| entity);
        }
        if syntax == LinkSyntax::Markdown {
            return self.note_entity_markdown(owner, source, target);
        }
        let lookup = self.lookups.get(owner).ok()?;
        let candidates = lookup.keys.get(&KnowledgeNote::normalized(target))?;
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

    fn note_entity_markdown(&self, owner: Entity, source: &Path, target: &str) -> Option<Entity> {
        let root = self.roots.get(owner).ok()?.root();
        let candidate = Self::resolve_relative_path(root, source, target)?;
        let exact = self.find_note_by_path(owner, &candidate);
        if exact.is_some() || candidate.extension().is_some() {
            return exact;
        }
        for extension in ["md", "markdown", "mdx"] {
            let mut with_ext = candidate.clone();
            with_ext.set_extension(extension);
            if let Some(entity) = self.find_note_by_path(owner, &with_ext) {
                return Some(entity);
            }
        }
        None
    }

    fn find_note_by_path(&self, owner: Entity, path: &Path) -> Option<Entity> {
        let lookup = self.lookups.get(owner).ok()?;
        lookup.paths.get(path).copied()
    }

    pub(crate) fn resolve(
        &self,
        owner: Entity,
        source: &Path,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        self.resolve_link(owner, source, LinkSyntax::Wiki, note, anchor)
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
                .and_then(|index| match syntax {
                    LinkSyntax::Wiki => Self::safe_candidate(index.root(), source, note),
                    LinkSyntax::Markdown => {
                        Self::safe_candidate_markdown(index.root(), source, note)
                    }
                })
                .unwrap_or_default();
            let title = if syntax == LinkSyntax::Markdown {
                Path::new(&Self::decode_percent(note.trim()))
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| note.trim().to_string())
            } else {
                note.trim().to_string()
            };
            return KnowledgeResolvedLink {
                path,
                title,
                line: None,
                exists: false,
            };
        };
        let (_, target, name, _, _) = self.notes.get(entity).unwrap();
        let line = anchor.and_then(|anchor| self.resolve_anchor_line(entity, anchor));
        KnowledgeResolvedLink {
            path: target.path.clone(),
            title: name.as_str().to_string(),
            line,
            exists: true,
        }
    }

    fn resolve_anchor_line(&self, entity: Entity, anchor: &str) -> Option<u32> {
        let (raw_key, block) = match anchor.strip_prefix('^') {
            Some(anchor) => (anchor, true),
            None => (anchor, false),
        };
        let decoded = Self::decode_percent(raw_key);
        let key = KnowledgeNote::normalized(&decoded);
        let slug = vmux_markdown::Heading::slugify(&decoded);
        let children = self.children.get(entity).ok()?;
        for child in children.iter() {
            let Ok(value) = self.anchors.get(child) else {
                continue;
            };
            if value.block == block
                && (value.key == key || (!block && !slug.is_empty() && value.slug == slug))
            {
                return Some(value.line);
            }
        }
        if block {
            let key = KnowledgeNote::normalized(&Self::decode_percent(anchor));
            for child in children.iter() {
                let Ok(value) = self.anchors.get(child) else {
                    continue;
                };
                if !value.block && value.key == key {
                    return Some(value.line);
                }
            }
        }
        None
    }

    fn resolve_relative_path(root: &Path, source: &Path, target: &str) -> Option<PathBuf> {
        let decoded = Self::decode_percent(target.trim());
        let relative = Path::new(&decoded);
        if decoded.is_empty() || relative.is_absolute() {
            return None;
        }
        let base = PathIdentity::resolve(source)
            .into_path_buf()
            .parent()
            .unwrap_or(root)
            .to_path_buf();
        let mut normalized = base;
        for component in relative.components() {
            match component {
                PathComponent::CurDir => {}
                PathComponent::ParentDir => {
                    if !normalized.pop() {
                        return None;
                    }
                }
                PathComponent::Normal(segment) => normalized.push(segment),
                PathComponent::RootDir | PathComponent::Prefix(_) => return None,
            }
        }
        normalized.starts_with(root).then_some(normalized)
    }

    fn safe_candidate_markdown(root: &Path, source: &Path, target: &str) -> Option<PathBuf> {
        let mut path = Self::resolve_relative_path(root, source, target)?;
        if path.extension().is_none() {
            path.set_extension("md");
        }
        path.starts_with(root).then_some(path)
    }

    fn decode_percent(input: &str) -> String {
        let bytes = input.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(high), Some(low)) = (
                    Self::hex_digit(bytes[index + 1]),
                    Self::hex_digit(bytes[index + 2]),
                )
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
        String::from_utf8(decoded).unwrap_or_else(|_| input.to_string())
    }

    fn hex_digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    fn safe_candidate(root: &Path, source: &Path, target: &str) -> Option<PathBuf> {
        let target = Path::new(target);
        if target.is_absolute()
            || target.components().any(|component| {
                !matches!(component, PathComponent::Normal(_) | PathComponent::CurDir)
            })
        {
            return None;
        }
        let base = if target.components().count() > 1 {
            root.to_path_buf()
        } else {
            PathIdentity::resolve(source)
                .into_path_buf()
                .parent()
                .unwrap_or(root)
                .to_path_buf()
        };
        let mut path = base.join(target);
        if path.extension().is_none() {
            path.set_extension("md");
        }
        path.starts_with(root).then_some(path)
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

#[derive(SystemParam)]
pub struct KnowledgeGraph<'w, 's> {
    pub(crate) resolver: KnowledgeResolver<'w, 's>,
    pub(crate) links: Query<
        'w,
        's,
        (
            &'static NoteLink,
            &'static ChildOf,
            &'static Order,
            Option<&'static LinkTarget>,
        ),
    >,
    pub(crate) children: Query<'w, 's, &'static Children>,
    incoming: Query<'w, 's, &'static IncomingLinks>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeResolvedLink {
    pub path: PathBuf,
    pub title: String,
    pub line: Option<u32>,
    pub exists: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeSearchHit {
    pub path: PathBuf,
    pub title: String,
    pub line: u32,
    pub preview: String,
    pub score: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeBacklink {
    pub path: PathBuf,
    pub title: String,
    pub line: u32,
    pub preview: String,
    pub unlinked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeBrokenLink {
    pub target: String,
    pub line: u32,
}

impl KnowledgeGraph<'_, '_> {
    pub fn root(&self, owner: Entity) -> Option<&Path> {
        self.resolver
            .roots
            .get(owner)
            .ok()
            .map(KnowledgeIndex::root)
    }

    pub fn index(&self) -> Option<(Entity, &KnowledgeIndex)> {
        self.resolver.indexes.single().ok()
    }

    pub fn resolve(
        &self,
        owner: Entity,
        source: &Path,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        self.resolver.resolve(owner, source, note, anchor)
    }

    pub fn resolve_link(
        &self,
        owner: Entity,
        source: &Path,
        syntax: LinkSyntax,
        note: &str,
        anchor: Option<&str>,
    ) -> KnowledgeResolvedLink {
        self.resolver
            .resolve_link(owner, source, syntax, note, anchor)
    }

    pub fn note_by_query(&self, owner: Entity, query: &str) -> Option<(PathBuf, String, String)> {
        let source = self.resolver.roots.get(owner).ok()?.root().join("index.md");
        let entity = self
            .resolver
            .note_entity(owner, &source, LinkSyntax::Wiki, query)?;
        let (_, note, name, _, _) = self.resolver.notes.get(entity).ok()?;
        Some((
            note.path.clone(),
            name.as_str().to_string(),
            note.text.clone(),
        ))
    }

    pub fn backlinks(&self, owner: Entity, path: &Path) -> Vec<KnowledgeBacklink> {
        let path = PathIdentity::resolve(path).into_path_buf();
        let Some(target) = self
            .resolver
            .note_entity(owner, &path, LinkSyntax::Wiki, "")
        else {
            return Vec::new();
        };
        let mut results = Vec::new();
        let Ok(incoming) = self.incoming.get(target) else {
            return Vec::new();
        };
        for entity in incoming.iter() {
            let Ok((link, parent, order, _)) = self.links.get(entity) else {
                continue;
            };
            let Ok((_, note, name, source_order, note_owner)) =
                self.resolver.notes.get(parent.parent())
            else {
                continue;
            };
            if note_owner.parent() != owner {
                continue;
            }
            results.push((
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
        results.sort_by(|left, right| {
            left.2
                .title
                .to_lowercase()
                .cmp(&right.2.title.to_lowercase())
                .then(left.2.line.cmp(&right.2.line))
                .then(left.0.cmp(&right.0))
                .then(left.1.cmp(&right.1))
        });
        results.into_iter().map(|(_, _, result)| result).collect()
    }

    pub fn broken_links(&self, owner: Entity, path: &Path) -> Vec<KnowledgeBrokenLink> {
        let path = PathIdentity::resolve(path).into_path_buf();
        let Some(source) = self
            .resolver
            .note_entity(owner, &path, LinkSyntax::Wiki, "")
        else {
            return Vec::new();
        };
        let mut results = Vec::new();
        let Ok(children) = self.children.get(source) else {
            return Vec::new();
        };
        for entity in children.iter() {
            let Ok((link, _, order, target)) = self.links.get(entity) else {
                continue;
            };
            if target.is_none() {
                results.push((
                    order.0,
                    KnowledgeBrokenLink {
                        target: link.link.note.clone(),
                        line: link.line,
                    },
                ));
            }
        }
        results.sort_by_key(|(order, _)| *order);
        results.into_iter().map(|(_, result)| result).collect()
    }

    pub fn unlinked_mentions(
        &self,
        owner: Entity,
        path: &Path,
        limit: usize,
    ) -> Vec<KnowledgeBacklink> {
        let linked = self
            .backlinks(owner, path)
            .into_iter()
            .map(|reference| reference.path)
            .collect::<HashSet<_>>();
        self.unlinked_mentions_excluding(owner, path, limit, &linked)
    }

    pub fn unlinked_mentions_excluding(
        &self,
        owner: Entity,
        path: &Path,
        limit: usize,
        linked: &HashSet<PathBuf>,
    ) -> Vec<KnowledgeBacklink> {
        let path = PathIdentity::resolve(path).into_path_buf();
        let Some(target) = self
            .resolver
            .note_entity(owner, &path, LinkSyntax::Wiki, "")
        else {
            return Vec::new();
        };
        let (_, target, name, _, _) = self.resolver.notes.get(target).unwrap();
        let mut terms = vec![name.as_str().to_string()];
        terms.extend(target.aliases.clone());
        terms.retain(|term| term.chars().count() >= 3);
        let mut ordered = Vec::new();
        for (_, note, name, order, parent) in &self.resolver.notes {
            if parent.parent() == owner {
                ordered.push((order.0, note, name));
            }
        }
        ordered.sort_by_key(|(order, _, _)| *order);
        let mut results = Vec::new();
        for (_, note, name) in ordered {
            if note.path == path || linked.contains(&note.path) {
                continue;
            }
            for (line, value) in note.text.lines().enumerate() {
                if terms
                    .iter()
                    .any(|term| KnowledgeNote::contains_term(value, term))
                {
                    results.push(KnowledgeBacklink {
                        path: note.path.clone(),
                        title: name.as_str().to_string(),
                        line: line as u32,
                        preview: value.trim().chars().take(240).collect(),
                        unlinked: true,
                    });
                    break;
                }
            }
            if results.len() >= limit {
                break;
            }
        }
        results
    }

    pub fn search(&self, owner: Entity, query: &str, limit: usize) -> Vec<KnowledgeSearchHit> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let terms = query.split_whitespace().collect::<Vec<_>>();
        let mut hits = Vec::new();
        for (_, note, name, _, parent) in &self.resolver.notes {
            if parent.parent() != owner {
                continue;
            }
            let title = name.as_str().to_lowercase();
            let relative = note.relative.to_lowercase();
            let aliases = note
                .aliases
                .iter()
                .map(|alias| alias.to_lowercase())
                .collect::<Vec<_>>();
            if !terms.iter().all(|term| {
                title.contains(term)
                    || relative.contains(term)
                    || aliases.iter().any(|alias| alias.contains(term))
                    || note.lowercase_text.contains(term)
            }) {
                continue;
            }
            let mut score = if title == query {
                1000
            } else if title.starts_with(&query) {
                750
            } else if title.contains(&query) {
                600
            } else if aliases.iter().any(|alias| alias == &query) {
                550
            } else if relative.contains(&query) {
                400
            } else {
                100
            };
            let mut line = 0;
            let mut preview = name.as_str().to_string();
            for (index, value) in note.text.lines().enumerate() {
                let lower = value.to_lowercase();
                if terms.iter().all(|term| lower.contains(term)) {
                    line = index as u32;
                    preview = value.trim().chars().take(240).collect();
                    score += 100;
                    break;
                }
            }
            hits.push(KnowledgeSearchHit {
                path: note.path.clone(),
                title: name.as_str().to_string(),
                line,
                preview,
                score,
            });
        }
        hits.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
                .then_with(|| left.path.cmp(&right.path))
        });
        hits.truncate(limit);
        hits
    }

    pub fn completions(&self, owner: Entity, prefix: &str, limit: usize) -> Vec<(String, String)> {
        let prefix = KnowledgeNote::normalized(prefix);
        let mut values = Vec::new();
        for (_, note, name, order, parent) in &self.resolver.notes {
            if parent.parent() != owner {
                continue;
            }
            let title = KnowledgeNote::normalized(name.as_str());
            let relative = KnowledgeNote::normalized(&note.relative);
            if prefix.is_empty()
                || title.contains(&prefix)
                || relative.contains(&prefix)
                || note
                    .aliases
                    .iter()
                    .any(|alias| KnowledgeNote::normalized(alias).contains(&prefix))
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
        values
            .into_iter()
            .take(limit)
            .map(|(_, title, relative, _)| (title, relative))
            .collect()
    }

    pub fn resolve_blocks(&self, owner: Entity, source: &Path, blocks: &mut [NoteBlock]) {
        for block in blocks {
            self.resolve_block(owner, source, &mut block.block);
        }
    }
}

impl KnowledgeGraph<'_, '_> {
    fn resolve_inlines(&self, owner: Entity, source: &Path, inlines: &mut [NoteInline]) {
        for inline in inlines {
            match inline {
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children) => self.resolve_inlines(owner, source, children),
                NoteInline::Link {
                    href,
                    inlines: children,
                    knowledge,
                } => {
                    self.resolve_inlines(owner, source, children);
                    if let Some(target) = knowledge.as_mut() {
                        let (note, anchor) = DocumentLink::split_target(&target.target);
                        let resolved = self.resolve_link(
                            owner,
                            source,
                            LinkSyntax::Wiki,
                            &note,
                            anchor.as_deref(),
                        );
                        target.path = resolved.path.to_string_lossy().into_owned();
                        target.line = resolved.line;
                        target.exists = resolved.exists;
                        if children.is_empty() && !resolved.title.is_empty() {
                            children.push(NoteInline::Text(resolved.title));
                        }
                    } else if DocumentLink::is_internal_markdown_href(href, false) {
                        let (note, anchor) = DocumentLink::split_target(href);
                        let resolved = self.resolve_link(
                            owner,
                            source,
                            LinkSyntax::Markdown,
                            &note,
                            anchor.as_deref(),
                        );
                        *knowledge = Some(NoteLinkTarget {
                            target: href.clone(),
                            path: resolved.path.to_string_lossy().into_owned(),
                            line: resolved.line,
                            exists: resolved.exists,
                            embed: false,
                        });
                    }
                }
                NoteInline::Text(_)
                | NoteInline::Code(_)
                | NoteInline::Image { .. }
                | NoteInline::SoftBreak
                | NoteInline::HardBreak => {}
            }
        }
    }

    fn resolve_block(&self, owner: Entity, source: &Path, block: &mut NoteBlockKind) {
        match block {
            NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                self.resolve_inlines(owner, source, inlines);
            }
            NoteBlockKind::List { items, .. } => {
                for item in items {
                    for block in &mut item.blocks {
                        self.resolve_block(owner, source, block);
                    }
                }
            }
            NoteBlockKind::BlockQuote { blocks } => {
                for block in blocks {
                    self.resolve_block(owner, source, block);
                }
            }
            NoteBlockKind::Table { header, rows, .. } => {
                for cell in header {
                    self.resolve_inlines(owner, source, cell);
                }
                for row in rows {
                    for cell in row {
                        self.resolve_inlines(owner, source, cell);
                    }
                }
            }
            NoteBlockKind::CodeBlock { .. }
            | NoteBlockKind::ThematicBreak
            | NoteBlockKind::Html { .. } => {}
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    struct GraphFixture {
        directory: tempfile::TempDir,
        app: App,
        owner: Entity,
    }

    impl GraphFixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(directory.path().join("projects")).unwrap();
            std::fs::write(directory.path().join("projects/alpha.md"), "---\ntitle: Alpha Project\naliases: [Alpha, A Project]\n---\n\n# Overview\n\nAlpha body ^alpha-block\n").unwrap();
            std::fs::write(
                directory.path().join("projects/source.md"),
                "# Source\n\nSee [[Alpha#Overview|the overview]] and [[Missing Note]].\n",
            )
            .unwrap();
            std::fs::write(
                directory.path().join("projects/mention.md"),
                "Alpha Project appears without a link.\n",
            )
            .unwrap();
            let mut app = App::new();
            app.add_plugins(KnowledgeGraphPlugin);
            let owner = app
                .world_mut()
                .spawn((KnowledgeIndex::default(), LiveKnowledge))
                .id();
            app.world_mut().flush();
            let mut fixture = Self {
                directory,
                app,
                owner,
            };
            fixture.refresh();
            fixture
        }

        fn refresh(&mut self) {
            let snapshot = RawSnapshot::capture(self.directory.path()).unwrap();
            self.app.world_mut().trigger(MaterializeKnowledge {
                entity: self.owner,
                snapshot,
            });
            self.app.world_mut().flush();
        }

        fn note(&mut self, path: &str) -> Entity {
            let path = self.directory.path().join(path);
            let path = PathIdentity::resolve(path).into_path_buf();
            self.app
                .world_mut()
                .query::<(Entity, &KnowledgeNote, &ChildOf)>()
                .iter(self.app.world())
                .find(|(_, note, owner)| owner.parent() == self.owner && note.path == path)
                .map(|(entity, _, _)| entity)
                .unwrap()
        }
    }

    #[test]
    fn resolves_titles_aliases_headings_and_safe_candidates_through_canonical_entities() {
        let mut fixture = GraphFixture::new();
        let owner = fixture.owner;
        let source = fixture.directory.path().join("projects/source.md");
        let expected =
            PathIdentity::resolve(fixture.directory.path().join("projects/Missing Note.md"))
                .into_path_buf();
        let (resolved, missing, block) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                (
                    graph.resolve(owner, &source, "Alpha", Some("Overview")),
                    graph.resolve(owner, &source, "Missing Note", None),
                    graph.resolve(owner, &source, "A Project", Some("^alpha-block")),
                )
            })
            .unwrap();
        assert!(resolved.exists);
        assert_eq!(resolved.title, "Alpha Project");
        assert_eq!(resolved.line, Some(5));
        assert_eq!(block.line, Some(7));
        assert!(!missing.exists);
        assert_eq!(missing.path, expected);
    }

    #[test]
    fn backlinks_broken_links_mentions_search_and_completions_use_the_same_note_graph() {
        let mut fixture = GraphFixture::new();
        let owner = fixture.owner;
        let alpha = fixture.directory.path().join("projects/alpha.md");
        let source = fixture.directory.path().join("projects/source.md");
        let (backlinks, broken, mentions, search, completions) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                (
                    graph.backlinks(owner, &alpha),
                    graph.broken_links(owner, &source),
                    graph.unlinked_mentions(owner, &alpha, 10),
                    graph.search(owner, "overview", 10),
                    graph.completions(owner, "alpha", 10),
                )
            })
            .unwrap();
        assert_eq!(backlinks.len(), 1);
        assert_eq!(backlinks[0].title, "Source");
        assert_eq!(broken[0].target, "Missing Note");
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].title, "mention");
        assert_eq!(search[0].title, "Alpha Project");
        assert_eq!(
            completions,
            [("Alpha Project".to_string(), "projects/alpha".to_string())]
        );
    }

    #[test]
    fn refresh_preserves_note_identity_and_retires_removed_references() {
        let mut fixture = GraphFixture::new();
        let alpha = fixture.note("projects/alpha.md");
        let source = fixture.note("projects/source.md");
        std::fs::remove_file(fixture.directory.path().join("projects/source.md")).unwrap();
        std::fs::write(
            fixture.directory.path().join("projects/alpha.md"),
            "# Replaced\n\nNew body\n",
        )
        .unwrap();
        fixture.refresh();
        assert_eq!(fixture.note("projects/alpha.md"), alpha);
        assert!(fixture.app.world().get_entity(source).is_err());
        let owner = fixture.owner;
        let path = fixture.directory.path().join("projects/alpha.md");
        let (resolved, backlinks) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                (
                    graph.resolve(owner, &path, "Replaced", None),
                    graph.backlinks(owner, &path),
                )
            })
            .unwrap();
        assert_eq!(resolved.title, "Replaced");
        assert!(backlinks.is_empty());
    }

    #[test]
    fn anchor_parsing_ignores_fences_and_requires_terminal_whitespace_delimited_blocks() {
        let mut fixture = GraphFixture::new();
        std::fs::write(
            fixture.directory.path().join("projects/alpha.md"),
            "# Alpha\nvalid ^block-id\n2^10\nx ^ y\n`code ^bad`\n```\n# Hidden\n````\n# Visible\n",
        )
        .unwrap();
        fixture.refresh();
        let owner = fixture.owner;
        let source = fixture.directory.path().join("projects/source.md");
        let (valid, invalid, fenced, visible) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                (
                    graph.resolve(owner, &source, "Alpha", Some("^block-id")),
                    graph.resolve(owner, &source, "Alpha", Some("^bad")),
                    graph.resolve(owner, &source, "Alpha", Some("Hidden")),
                    graph.resolve(owner, &source, "Alpha", Some("Visible")),
                )
            })
            .unwrap();
        assert_eq!(valid.line, Some(1));
        assert!(invalid.line.is_none());
        assert!(fenced.line.is_none());
        assert_eq!(visible.line, Some(8));
    }

    #[test]
    fn scoped_rename_catalog_does_not_replace_the_live_catalog_and_retirement_is_scoped() {
        let mut fixture = GraphFixture::new();
        let live_note = fixture.note("projects/alpha.md");
        let scope = fixture
            .app
            .world_mut()
            .spawn(KnowledgeIndex::default())
            .id();
        let root = fixture.directory.path().canonicalize().unwrap();
        let snapshot = RawSnapshot {
            root: root.clone(),
            files: vec![RawNote {
                path: root.join("projects/alpha.md"),
                text: "# Scoped title\n".to_string(),
            }],
        };
        fixture.app.world_mut().trigger(MaterializeKnowledge {
            entity: scope,
            snapshot,
        });
        fixture.app.world_mut().flush();
        let live = fixture.owner;
        let source = root.join("projects/source.md");
        let (public, scoped) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                (
                    graph.resolve(live, &source, "Alpha", None),
                    graph.resolve(scope, &source, "Scoped title", None),
                )
            })
            .unwrap();
        assert_eq!(public.title, "Alpha Project");
        assert_eq!(scoped.title, "Scoped title");
        fixture
            .app
            .world_mut()
            .trigger(RetireKnowledge { entity: scope });
        fixture.app.world_mut().flush();
        assert!(fixture.app.world().get::<KnowledgeIndex>(scope).is_none());
        assert_eq!(fixture.note("projects/alpha.md"), live_note);
        assert!(
            fixture
                .app
                .world()
                .get::<KnowledgeIndex>(live)
                .unwrap()
                .loaded()
        );
    }

    #[test]
    fn relative_markdown_links_share_resolution_backlinks_broken_state_and_block_projection() {
        let mut fixture = GraphFixture::new();
        std::fs::write(
            fixture.directory.path().join("projects/alpha.md"),
            "---\ntitle: Alpha Project\n---\n\n# Getting Started\n\nBody ^alpha-block\n",
        )
        .unwrap();
        std::fs::write(
            fixture.directory.path().join("projects/source.md"),
            "# Source\n\nRead [Guide](alpha.md#getting-started), [Block](./alpha.md#^alpha-block), [Missing](missing.md), [Escape](../../../etc/passwd), [Web](https://vmux.ai), and `[[Fake]]`.\n",
        )
        .unwrap();
        fixture.refresh();
        let owner = fixture.owner;
        let alpha = fixture.directory.path().join("projects/alpha.md");
        let source = fixture.directory.path().join("projects/source.md");
        let expected_missing =
            PathIdentity::resolve(fixture.directory.path().join("projects/missing.md"))
                .into_path_buf();
        let (backlinks, broken, heading, block, missing, escaped, blocks) = fixture
            .app
            .world_mut()
            .run_system_once(move |graph: KnowledgeGraph| {
                let mut blocks = vec![NoteBlock {
                    start_line: 2,
                    end_line: 3,
                    source: String::new(),
                    block: NoteBlockKind::Paragraph {
                        inlines: vec![
                            NoteInline::Link {
                                href: "alpha.md#getting-started".into(),
                                inlines: vec![NoteInline::Strong(vec![NoteInline::Text(
                                    "Guide".into(),
                                )])],
                                knowledge: None,
                            },
                            NoteInline::Link {
                                href: "https://vmux.ai".into(),
                                inlines: vec![NoteInline::Text("Web".into())],
                                knowledge: None,
                            },
                        ],
                    },
                }];
                graph.resolve_blocks(owner, &source, &mut blocks);
                (
                    graph.backlinks(owner, &alpha),
                    graph.broken_links(owner, &source),
                    graph.resolve_link(
                        owner,
                        &source,
                        LinkSyntax::Markdown,
                        "alpha.md",
                        Some("getting-started"),
                    ),
                    graph.resolve_link(
                        owner,
                        &source,
                        LinkSyntax::Markdown,
                        "./alpha.md",
                        Some("^alpha-block"),
                    ),
                    graph.resolve_link(owner, &source, LinkSyntax::Markdown, "missing.md", None),
                    graph.resolve_link(
                        owner,
                        &source,
                        LinkSyntax::Markdown,
                        "../../../etc/passwd",
                        None,
                    ),
                    blocks,
                )
            })
            .unwrap();
        assert_eq!(backlinks.len(), 2);
        assert_eq!(broken.len(), 2);
        assert_eq!(broken[0].target, "missing.md");
        assert!(heading.exists);
        assert_eq!(heading.line, Some(4));
        assert!(block.exists);
        assert_eq!(block.line, Some(6));
        assert!(!missing.exists);
        assert_eq!(missing.path, expected_missing);
        assert!(!escaped.exists);
        assert!(escaped.path.as_os_str().is_empty());
        let NoteBlockKind::Paragraph { inlines } = &blocks[0].block else {
            panic!("expected paragraph");
        };
        assert!(matches!(
            &inlines[0],
            NoteInline::Link {
                knowledge: Some(target),
                ..
            } if target.exists && target.line == Some(4)
        ));
        assert!(matches!(
            &inlines[1],
            NoteInline::Link {
                knowledge: None,
                ..
            }
        ));
    }
}
