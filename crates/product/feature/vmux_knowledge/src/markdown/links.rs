use std::path::{Component as PathComponent, Path, PathBuf};

use vmux_ecs::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};
use vmux_markdown::{DocumentLink, LinkSyntax};
use vmux_path::{PathIdentity, ScopedPath};

use crate::KnowledgeResolvedLink;

#[derive(Clone, Copy)]
pub(crate) struct VaultLinkPath<'a> {
    root: &'a Path,
    source: &'a Path,
}

impl<'a> VaultLinkPath<'a> {
    pub(crate) fn new(root: &'a Path, source: &'a Path) -> Self {
        Self { root, source }
    }

    pub(crate) fn markdown_candidates(self, target: &str) -> Vec<PathBuf> {
        let Some(candidate) = self.resolve_relative(target) else {
            return Vec::new();
        };
        if candidate
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx")
            })
        {
            return vec![candidate];
        }
        let mut candidates = vec![candidate.clone()];
        for suffix in [".md", ".markdown", ".mdx"] {
            let mut os = candidate.as_os_str().to_os_string();
            os.push(suffix);
            candidates.push(PathBuf::from(os));
        }
        candidates
    }

    fn resolve_relative(self, target: &str) -> Option<PathBuf> {
        let decoded = LinkText(target.trim()).decode_percent();
        let relative = Path::new(&decoded);
        if decoded.is_empty() || relative.is_absolute() {
            return None;
        }
        let base = PathIdentity::resolve(self.source)
            .into_path_buf()
            .parent()
            .unwrap_or(self.root)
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
        if !normalized.starts_with(self.root) {
            return None;
        }
        ScopedPath::resolve(self.root, &normalized)
            .ok()
            .map(ScopedPath::into_path_buf)
    }

    pub(crate) fn safe_candidate(self, syntax: LinkSyntax, target: &str) -> Option<PathBuf> {
        if syntax == LinkSyntax::Markdown {
            let mut path = self.resolve_relative(target)?;
            if path.extension().is_none() {
                path.set_extension("md");
            }
            return ScopedPath::resolve(self.root, &path)
                .ok()
                .map(ScopedPath::into_path_buf);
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
            self.root.to_path_buf()
        } else {
            PathIdentity::resolve(self.source)
                .into_path_buf()
                .parent()
                .unwrap_or(self.root)
                .to_path_buf()
        };
        let mut path = base.join(target);
        if path.extension().is_none() {
            path.set_extension("md");
        }
        ScopedPath::resolve(self.root, &path)
            .ok()
            .map(ScopedPath::into_path_buf)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LinkText<'a>(pub(crate) &'a str);

impl LinkText<'_> {
    pub(crate) fn fallback_title(self, syntax: LinkSyntax) -> String {
        if syntax == LinkSyntax::Markdown {
            Path::new(&Self(self.0.trim()).decode_percent())
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.0.trim().to_string())
        } else {
            self.0.trim().to_string()
        }
    }

    pub(crate) fn decode_percent(self) -> String {
        let bytes = self.0.as_bytes();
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
        String::from_utf8(decoded).unwrap_or_else(|_| self.0.to_string())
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

pub(crate) struct NoteBlocks<'a>(pub(crate) &'a mut [NoteBlock]);

impl NoteBlocks<'_> {
    pub(crate) fn resolve<F>(self, resolve: &mut F)
    where
        F: FnMut(LinkSyntax, &str, Option<&str>) -> KnowledgeResolvedLink,
    {
        for block in self.0 {
            Self::resolve_block(&mut block.block, resolve);
        }
    }

    fn resolve_block<F>(block: &mut NoteBlockKind, resolve: &mut F)
    where
        F: FnMut(LinkSyntax, &str, Option<&str>) -> KnowledgeResolvedLink,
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
        F: FnMut(LinkSyntax, &str, Option<&str>) -> KnowledgeResolvedLink,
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
                        let resolved = resolve(LinkSyntax::Wiki, &note, anchor.as_deref());
                        target.path = resolved.path.to_string_lossy().into_owned();
                        target.line = resolved.line;
                        target.exists = resolved.exists;
                        if children.is_empty() && !resolved.title.is_empty() {
                            children.push(NoteInline::Text(resolved.title));
                        }
                    } else if DocumentLink::is_internal_markdown_href(href, false) {
                        let (note, anchor) = DocumentLink::split_target(href);
                        let resolved = resolve(LinkSyntax::Markdown, &note, anchor.as_deref());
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
}
