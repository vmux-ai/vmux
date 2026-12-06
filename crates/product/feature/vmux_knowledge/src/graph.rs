use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;
use vmux_ecs::event::NoteBlock;
use vmux_markdown::LinkSyntax;
use vmux_path::PathIdentity;

use crate::markdown::NoteBlocks;
use index::KnowledgeIndexPlugin;

pub(crate) use index::KnowledgeResolver;
pub(crate) use model::{IncomingLinks, KnowledgeNote, LinkTarget, NoteLink};
pub use model::{
    KnowledgeIndex, KnowledgeReady, LiveKnowledge, MaterializeKnowledge, RetireKnowledge,
};

mod index;
mod model;
#[cfg(test)]
mod tests;

pub struct KnowledgeGraphPlugin;

impl Plugin for KnowledgeGraphPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(KnowledgeIndexPlugin);
    }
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
            .map(|index| index.root.as_path())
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
        self.resolver
            .resolve_link(owner, source, LinkSyntax::Wiki, note, anchor)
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
        let source = self.resolver.roots.get(owner).ok()?.root.join("index.md");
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
                    .any(|term| model::NoteText(value).contains_term(term))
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
        let matcher = SearchMatcher {
            query: &query,
            terms: &terms,
        };
        let mut hits = Vec::new();
        for (_, note, name, _, parent) in &self.resolver.notes {
            if parent.parent() == owner
                && let Some(hit) = matcher.score(note, name)
            {
                hits.push(hit);
            }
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
        let prefix = model::NoteText(prefix).normalized();
        let mut values = Vec::new();
        for (_, note, name, order, parent) in &self.resolver.notes {
            if parent.parent() != owner {
                continue;
            }
            let title = model::NoteText(name.as_str()).normalized();
            let relative = model::NoteText(&note.relative).normalized();
            if prefix.is_empty()
                || title.contains(&prefix)
                || relative.contains(&prefix)
                || note
                    .aliases
                    .iter()
                    .any(|alias| model::NoteText(alias).normalized().contains(&prefix))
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
        NoteBlocks(blocks).resolve(&mut |syntax, note, anchor| {
            self.resolve_link(owner, source, syntax, note, anchor)
        });
    }
}

struct SearchMatcher<'a> {
    query: &'a str,
    terms: &'a [&'a str],
}

impl SearchMatcher<'_> {
    fn score(&self, note: &KnowledgeNote, name: &Name) -> Option<KnowledgeSearchHit> {
        let title = name.as_str().to_lowercase();
        let relative = note.relative.to_lowercase();
        let aliases = note
            .aliases
            .iter()
            .map(|alias| alias.to_lowercase())
            .collect::<Vec<_>>();
        if !self.terms.iter().all(|term| {
            title.contains(term)
                || relative.contains(term)
                || aliases.iter().any(|alias| alias.contains(term))
                || note.lowercase_text.contains(term)
        }) {
            return None;
        }
        let mut score = if title == self.query {
            1000
        } else if title.starts_with(self.query) {
            750
        } else if title.contains(self.query) {
            600
        } else if aliases.iter().any(|alias| alias == self.query) {
            550
        } else if relative.contains(self.query) {
            400
        } else {
            100
        };
        let mut line = 0;
        let mut preview = name.as_str().to_string();
        for (index, value) in note.text.lines().enumerate() {
            let lower = value.to_lowercase();
            if self.terms.iter().all(|term| lower.contains(term)) {
                line = index as u32;
                preview = value.trim().chars().take(240).collect();
                score += 100;
                break;
            }
        }
        Some(KnowledgeSearchHit {
            path: note.path.clone(),
            title: name.as_str().to_string(),
            line,
            preview,
            score,
        })
    }
}
