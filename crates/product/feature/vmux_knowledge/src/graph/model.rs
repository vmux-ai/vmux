use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use vmux_markdown::{Document as MarkdownDocument, DocumentLink, Heading, Parser};

use crate::markdown::LinkText;
use crate::{RawNote, RawSnapshot};

#[derive(Component, Default)]
pub struct KnowledgeIndex {
    pub root: PathBuf,
    pub loaded: bool,
    pub(super) revision: u64,
}

#[derive(Component)]
pub struct LiveKnowledge;

#[derive(Component, Default)]
pub(crate) struct Lookup {
    pub(super) keys: HashMap<String, Vec<(Entity, PathBuf, String)>>,
    pub(super) paths: HashMap<PathBuf, Entity>,
}

#[derive(Component)]
pub(crate) struct KnowledgeNote {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) text: String,
    pub(super) lowercase_text: String,
}

pub(crate) struct NoteText<'a>(pub(crate) &'a str);

impl NoteText<'_> {
    pub(crate) fn normalized(&self) -> String {
        let value = self.0.trim();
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

    pub(super) fn contains_term(&self, term: &str) -> bool {
        let line = self.0.to_lowercase();
        let term = term.to_lowercase();
        if term.is_empty() {
            return false;
        }
        let mut offset = 0;
        while let Some(found) = line.get(offset..).and_then(|s| s.find(&term)) {
            let start = offset + found;
            let end = start + term.len();
            let left = line.get(..start).and_then(|s| s.chars().next_back());
            let right = line.get(end..).and_then(|s| s.chars().next());
            if left.is_none_or(|character| !character.is_alphanumeric())
                && right.is_none_or(|character| !character.is_alphanumeric())
            {
                return true;
            }
            let Some(ch) = line.get(start..).and_then(|s| s.chars().next()) else {
                break;
            };
            offset = start + ch.len_utf8();
        }
        false
    }
}

pub(crate) struct NoteRoot<'a>(pub(crate) &'a Path);

impl NoteRoot<'_> {
    pub(crate) fn relative(&self, path: &Path) -> String {
        let mut relative = path.strip_prefix(self.0).unwrap_or(path).to_path_buf();
        relative.set_extension("");
        relative.to_string_lossy().replace('\\', "/")
    }

    pub(super) fn capture(
        &self,
        file: RawNote,
    ) -> (KnowledgeNote, Name, Vec<Anchor>, Vec<NoteLink>) {
        let document = Parser::parse_document(&file.text);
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
        let anchors = NoteAnchors(&document).build();
        let links = NoteLinks(&document).build();
        let relative = self.relative(&file.path);
        let lowercase_text = file.text.to_lowercase();
        (
            KnowledgeNote {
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

    pub(super) fn note_keys(note: &KnowledgeNote, title: &str) -> Vec<String> {
        let mut values = vec![note.relative.clone(), title.to_string()];
        if let Some(stem) = note.path.file_stem() {
            values.push(stem.to_string_lossy().into_owned());
        }
        values.extend(note.aliases.clone());
        let mut keys = Vec::new();
        for value in values {
            let key = NoteText(&value).normalized();
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }
}

#[derive(Component)]
pub(crate) struct Anchor {
    key: String,
    slug: String,
    line: u32,
    block: bool,
}

struct NoteAnchors<'a>(&'a MarkdownDocument);

impl NoteAnchors<'_> {
    fn build(&self) -> Vec<Anchor> {
        let mut anchors = Vec::new();
        let mut headings = HashSet::new();
        let mut blocks = HashSet::new();
        for heading in &self.0.headings {
            let key = NoteText(&heading.text).normalized();
            if !key.is_empty() && headings.insert(key.clone()) {
                anchors.push(Anchor {
                    key,
                    slug: heading.slug.clone(),
                    line: heading.line,
                    block: false,
                });
            }
        }
        for block in &self.0.block_anchors {
            let key = NoteText(&block.id).normalized();
            if !key.is_empty() && blocks.insert(key.clone()) {
                anchors.push(Anchor {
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

pub(super) struct AnchorLookup<'a>(pub(super) &'a str);

impl AnchorLookup<'_> {
    pub(super) fn match_line<'a>(
        &self,
        anchors: impl Iterator<Item = &'a Anchor> + Clone,
    ) -> Option<u32> {
        let (raw_key, block) = match self.0.strip_prefix('^') {
            Some(anchor) => (anchor, true),
            None => (self.0, false),
        };
        let decoded = String::from(LinkText(raw_key));
        let key = NoteText(&decoded).normalized();
        let slug = Heading::slugify(&decoded);
        for value in anchors.clone() {
            if value.block == block
                && (value.key == key || (!block && !slug.is_empty() && value.slug == slug))
            {
                return Some(value.line);
            }
        }
        if block {
            let fallback = NoteText(&String::from(LinkText(self.0))).normalized();
            for value in anchors {
                if !value.block && value.key == fallback {
                    return Some(value.line);
                }
            }
        }
        None
    }
}

#[derive(Component)]
pub(crate) struct NoteLink {
    pub(crate) link: DocumentLink,
    pub(crate) line: u32,
    pub(crate) preview: String,
}

struct NoteLinks<'a>(&'a MarkdownDocument);

impl NoteLinks<'_> {
    fn build(&self) -> Vec<NoteLink> {
        let mut links = Vec::new();
        for link in self.0.internal_links() {
            let line = link.line;
            let preview = link.preview.clone();
            links.push(NoteLink {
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
pub(super) struct RebuildKnowledge {
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct ResolveKnowledge {
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub(super) struct PublishKnowledge {
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
pub struct RetireKnowledge {
    pub entity: Entity,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_term_handles_empty_term_and_overlapping_word_boundaries() {
        assert!(!NoteText("hello").contains_term(""));
        assert!(NoteText("xa-a-a").contains_term("a-a"));
        assert!(NoteText("xfoo foo foo").contains_term("foo foo"));
        assert!(!NoteText("foobar").contains_term("foo"));
    }
}

#[derive(EntityEvent)]
pub struct KnowledgeReady {
    pub entity: Entity,
}
