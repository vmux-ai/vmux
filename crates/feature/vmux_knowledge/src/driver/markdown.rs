#[cfg(host)]
use std::path::{Component as PathComponent, Path, PathBuf};

use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind};
#[cfg(host)]
use vmux_ecs::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};
#[cfg(host)]
use vmux_markdown::{DocumentLink, LinkSyntax};
use vmux_markdown::{FrontmatterMetadata, PropertyKind};
#[cfg(host)]
use vmux_path::PathIdentity;

#[cfg(host)]
pub(crate) struct LinkCodec;

#[cfg(host)]
impl LinkCodec {
    pub(crate) fn markdown_candidates(root: &Path, source: &Path, target: &str) -> Vec<PathBuf> {
        let Some(candidate) = Self::resolve_relative_path(root, source, target) else {
            return Vec::new();
        };
        if candidate.extension().is_some() {
            return vec![candidate];
        }
        let mut candidates = vec![candidate.clone()];
        for extension in ["md", "markdown", "mdx"] {
            let mut with_ext = candidate.clone();
            with_ext.set_extension(extension);
            candidates.push(with_ext);
        }
        candidates
    }

    pub(crate) fn resolve_relative_path(
        root: &Path,
        source: &Path,
        target: &str,
    ) -> Option<PathBuf> {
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

    pub(crate) fn safe_candidate(
        root: &Path,
        source: &Path,
        syntax: LinkSyntax,
        target: &str,
    ) -> Option<PathBuf> {
        if syntax == LinkSyntax::Markdown {
            let mut path = Self::resolve_relative_path(root, source, target)?;
            if path.extension().is_none() {
                path.set_extension("md");
            }
            return path.starts_with(root).then_some(path);
        }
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

    pub(crate) fn fallback_title(syntax: LinkSyntax, note: &str) -> String {
        if syntax == LinkSyntax::Markdown {
            Path::new(&Self::decode_percent(note.trim()))
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| note.trim().to_string())
        } else {
            note.trim().to_string()
        }
    }

    pub(crate) fn decode_percent(input: &str) -> String {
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

    pub(crate) fn resolve_blocks<F>(blocks: &mut [NoteBlock], resolve: &mut F)
    where
        F: FnMut(LinkSyntax, &str, Option<&str>) -> (PathBuf, String, Option<u32>, bool),
    {
        for block in blocks {
            Self::resolve_block(&mut block.block, resolve);
        }
    }

    fn resolve_block<F>(block: &mut NoteBlockKind, resolve: &mut F)
    where
        F: FnMut(LinkSyntax, &str, Option<&str>) -> (PathBuf, String, Option<u32>, bool),
    {
        match block {
            NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                Self::resolve_inlines(inlines, resolve);
            }
            NoteBlockKind::List { items, .. } => {
                for item in items {
                    for child in &mut item.blocks {
                        Self::resolve_block(child, resolve);
                    }
                }
            }
            NoteBlockKind::BlockQuote { blocks } => {
                for child in blocks {
                    Self::resolve_block(child, resolve);
                }
            }
            NoteBlockKind::Table { header, rows, .. } => {
                for cell in header {
                    Self::resolve_inlines(cell, resolve);
                }
                for row in rows {
                    for cell in row {
                        Self::resolve_inlines(cell, resolve);
                    }
                }
            }
            NoteBlockKind::CodeBlock { .. }
            | NoteBlockKind::ThematicBreak
            | NoteBlockKind::Html { .. } => {}
        }
    }

    fn resolve_inlines<F>(inlines: &mut [NoteInline], resolve: &mut F)
    where
        F: FnMut(LinkSyntax, &str, Option<&str>) -> (PathBuf, String, Option<u32>, bool),
    {
        for inline in inlines {
            match inline {
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children) => Self::resolve_inlines(children, resolve),
                NoteInline::Link {
                    href,
                    inlines: children,
                    knowledge,
                } => {
                    Self::resolve_inlines(children, resolve);
                    if let Some(target) = knowledge.as_mut() {
                        let (note, anchor) = DocumentLink::split_target(&target.target);
                        let (path, title, line, exists) =
                            resolve(LinkSyntax::Wiki, &note, anchor.as_deref());
                        target.path = path.to_string_lossy().into_owned();
                        target.line = line;
                        target.exists = exists;
                        if children.is_empty() && !title.is_empty() {
                            children.push(NoteInline::Text(title));
                        }
                    } else if DocumentLink::is_internal_markdown_href(href, false) {
                        let (note, anchor) = DocumentLink::split_target(href);
                        let (path, _, line, exists) =
                            resolve(LinkSyntax::Markdown, &note, anchor.as_deref());
                        *knowledge = Some(NoteLinkTarget {
                            target: href.clone(),
                            path: path.to_string_lossy().into_owned(),
                            line,
                            exists,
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

    fn hex_digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownMetadata {
    pub title: String,
    pub aliases: Vec<String>,
    pub properties: Vec<KnowledgeProperty>,
    pub title_line: Option<u32>,
    pub body_offset: usize,
}

impl MarkdownMetadata {
    pub fn from_frontmatter(frontmatter: FrontmatterMetadata) -> Self {
        let mut properties = Vec::with_capacity(frontmatter.properties.len());
        for property in frontmatter.properties {
            properties.push(KnowledgeProperty {
                key: property.key,
                kind: Self::property_kind(property.kind),
                values: property.values,
            });
        }
        Self {
            title: frontmatter.title,
            aliases: frontmatter.aliases,
            properties,
            title_line: frontmatter.title_line,
            body_offset: frontmatter.body_offset,
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::from_frontmatter(FrontmatterMetadata::parse(text))
    }

    fn property_kind(kind: PropertyKind) -> KnowledgePropertyKind {
        match kind {
            PropertyKind::Text => KnowledgePropertyKind::Text,
            PropertyKind::Number => KnowledgePropertyKind::Number,
            PropertyKind::Checkbox => KnowledgePropertyKind::Checkbox,
            PropertyKind::Date => KnowledgePropertyKind::Date,
            PropertyKind::List => KnowledgePropertyKind::List,
            PropertyKind::Link => KnowledgePropertyKind::Link,
            PropertyKind::Tags => KnowledgePropertyKind::Tags,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_frontmatter_title_and_body() {
        let text = "---\ntitle: \"Page title\"\ntags: [#one]\n---\n\nBody\n";
        let metadata = MarkdownMetadata::parse(text);
        assert_eq!(metadata.title, "Page title");
        assert_eq!(metadata.title_line, Some(1));
        assert_eq!(metadata.properties.len(), 2);
        assert_eq!(metadata.properties[1].kind, KnowledgePropertyKind::Tags);
        assert_eq!(metadata.properties[1].values, ["one"]);
        assert_eq!(&text[metadata.body_offset..], "\nBody\n");
    }

    #[test]
    fn parses_quoted_titles_and_alias_lists_without_splitting_commas() {
        let text =
            "---\ntitle: \"Research, Notes\"\naliases:\n  - RN\n  - \"Reading Notes\"\n---\n";
        let metadata = MarkdownMetadata::parse(text);
        assert_eq!(metadata.title, "Research, Notes");
        assert_eq!(metadata.aliases, ["RN", "Reading Notes"]);
    }

    #[test]
    fn inline_list_title_keeps_the_title_source_line() {
        let metadata =
            MarkdownMetadata::parse("---\nstatus: draft\ntitle: [Primary, Alias]\n---\n");
        assert_eq!(metadata.title, "Primary");
        assert_eq!(metadata.title_line, Some(2));
    }

    #[test]
    fn ignores_incomplete_or_non_frontmatter_metadata() {
        assert_eq!(
            MarkdownMetadata::parse("# Title\n"),
            MarkdownMetadata::default()
        );
        assert_eq!(
            MarkdownMetadata::parse("---\ntitle: Missing close\n"),
            MarkdownMetadata::default()
        );
    }

    #[test]
    fn parses_typed_frontmatter_properties() {
        let metadata = MarkdownMetadata::parse(
            "---\npublished: true\nrating: 4.5\ndue: 2026-07-25\nrelated: '[[Roadmap]]'\npeople:\n  - Ada\n  - Lin\n---\n",
        );
        let kinds = metadata
            .properties
            .iter()
            .map(|property| property.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            [
                KnowledgePropertyKind::Checkbox,
                KnowledgePropertyKind::Number,
                KnowledgePropertyKind::Date,
                KnowledgePropertyKind::Link,
                KnowledgePropertyKind::List,
            ]
        );
        assert_eq!(metadata.properties[4].values, ["Ada", "Lin"]);
    }
}
