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

impl From<NoteText<'_>> for String {
    fn from(text: NoteText<'_>) -> Self {
        let value = text.0.trim();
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
}

pub(crate) struct TermMention<'a>(pub(crate) &'a str, pub(crate) &'a str);

impl From<TermMention<'_>> for bool {
    fn from(TermMention(raw_line, raw_term): TermMention<'_>) -> Self {
        let line = raw_line.to_lowercase();
        let term = raw_term.to_lowercase();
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

pub(super) struct RelativeNotePath<'a>(pub(super) &'a Path, pub(super) &'a Path);

impl From<RelativeNotePath<'_>> for String {
    fn from(RelativeNotePath(root, path): RelativeNotePath<'_>) -> Self {
        let mut relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        relative.set_extension("");
        relative.to_string_lossy().replace('\\', "/")
    }
}

pub(super) struct CapturedNote<'a>(pub(super) &'a Path, pub(super) RawNote);

impl From<CapturedNote<'_>> for (KnowledgeNote, Name, Vec<Anchor>, Vec<NoteLink>) {
    fn from(CapturedNote(root, file): CapturedNote<'_>) -> Self {
        let document = MarkdownDocument::from((Parser::DOCUMENT, file.text.as_str()));
        let title = if !document.frontmatter.title.is_empty() {
            document.frontmatter.title.clone()
        } else if let Ok(heading) = <&str>::try_from(&document) {
            heading.to_string()
        } else {
            file.path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let anchors = Vec::<Anchor>::from(NoteAnchors(&document));
        let links = Vec::<NoteLink>::from(NoteLinks(&document));
        let relative = String::from(RelativeNotePath(root, &file.path));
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
}

pub(super) struct NoteKeys<'a>(pub(super) &'a KnowledgeNote, pub(super) &'a str);

impl From<NoteKeys<'_>> for Vec<String> {
    fn from(NoteKeys(note, title): NoteKeys<'_>) -> Self {
        let mut values = vec![note.relative.clone(), title.to_string()];
        if let Some(stem) = note.path.file_stem() {
            values.push(stem.to_string_lossy().into_owned());
        }
        values.extend(note.aliases.clone());
        let mut keys = Self::new();
        for value in values {
            let key = String::from(NoteText(&value));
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

impl From<NoteAnchors<'_>> for Vec<Anchor> {
    fn from(source: NoteAnchors<'_>) -> Self {
        let mut anchors = Self::new();
        let mut headings = HashSet::new();
        let mut blocks = HashSet::new();
        for heading in &source.0.headings {
            let key = String::from(NoteText(&heading.text));
            if !key.is_empty() && headings.insert(key.clone()) {
                anchors.push(Anchor {
                    key,
                    slug: heading.slug.clone(),
                    line: heading.line,
                    block: false,
                });
            }
        }
        for block in &source.0.block_anchors {
            let key = String::from(NoteText(&block.id));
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

pub(super) struct AnchorLine(pub(super) Option<u32>);

impl From<(&str, &[&Anchor])> for AnchorLine {
    fn from((anchor, anchors): (&str, &[&Anchor])) -> Self {
        let (raw_key, block) = match anchor.strip_prefix('^') {
            Some(stripped) => (stripped, true),
            None => (anchor, false),
        };
        let decoded = String::from(LinkText(raw_key));
        let key = String::from(NoteText(&decoded));
        let slug = Heading::from(decoded.as_str()).slug;
        for value in anchors {
            if value.block == block
                && (value.key == key || (!block && !slug.is_empty() && value.slug == slug))
            {
                return Self(Some(value.line));
            }
        }
        if block {
            let fallback = String::from(NoteText(&String::from(LinkText(anchor))));
            for value in anchors {
                if !value.block && value.key == fallback {
                    return Self(Some(value.line));
                }
            }
        }
        Self(None)
    }
}

#[derive(Component)]
pub(crate) struct NoteLink {
    pub(crate) link: DocumentLink,
    pub(crate) line: u32,
    pub(crate) preview: String,
}

struct NoteLinks<'a>(&'a MarkdownDocument);

impl From<NoteLinks<'_>> for Vec<NoteLink> {
    fn from(source: NoteLinks<'_>) -> Self {
        let mut links = Self::new();
        for link in Vec::<DocumentLink>::from(source.0) {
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
        assert!(!bool::from(TermMention("hello", "")));
        assert!(bool::from(TermMention("xa-a-a", "a-a")));
        assert!(bool::from(TermMention("xfoo foo foo", "foo foo")));
        assert!(!bool::from(TermMention("foobar", "foo")));
    }
}

#[derive(EntityEvent)]
pub struct KnowledgeReady {
    pub entity: Entity,
}
