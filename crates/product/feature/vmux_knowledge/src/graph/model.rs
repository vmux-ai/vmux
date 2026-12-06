use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use vmux_markdown::{DocumentLink, Heading, MarkdownDocument, MarkdownParser};

use crate::markdown::LinkText;
use crate::{RawNote, RawSnapshot};

#[derive(Component, Default)]
pub struct KnowledgeIndex {
    pub(super) root: PathBuf,
    pub(super) loaded: bool,
    pub(super) revision: u64,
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
pub(super) struct Lookup {
    pub(super) keys: HashMap<String, Vec<Entity>>,
    pub(super) paths: HashMap<PathBuf, Entity>,
}

#[derive(Component)]
pub(crate) struct KnowledgeNote {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
    pub(super) aliases: Vec<String>,
    pub(crate) text: String,
    pub(super) lowercase_text: String,
}

impl KnowledgeNote {
    pub(super) fn capture(root: &Path, file: RawNote) -> (Self, Name, Vec<Anchor>, Vec<NoteLink>) {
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

    pub(super) fn keys(&self, title: &str) -> Vec<String> {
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

    pub(super) fn contains_term(line: &str, term: &str) -> bool {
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
pub(super) struct Anchor {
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

    pub(super) fn match_line<'a>(
        anchors: impl Iterator<Item = &'a Self> + Clone,
        anchor: &str,
    ) -> Option<u32> {
        let (raw_key, block) = match anchor.strip_prefix('^') {
            Some(anchor) => (anchor, true),
            None => (anchor, false),
        };
        let decoded = LinkText(raw_key).decode_percent();
        let key = KnowledgeNote::normalized(&decoded);
        let slug = Heading::slugify(&decoded);
        for value in anchors.clone() {
            if value.block == block
                && (value.key == key || (!block && !slug.is_empty() && value.slug == slug))
            {
                return Some(value.line);
            }
        }
        if block {
            let fallback = KnowledgeNote::normalized(&LinkText(anchor).decode_percent());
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
    pub(super) line: u32,
    pub(super) preview: String,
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

#[derive(EntityEvent)]
pub struct KnowledgeReady {
    pub entity: Entity,
}
