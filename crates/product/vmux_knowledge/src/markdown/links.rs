use std::path::{Component as PathComponent, Path, PathBuf};

#[cfg(test)]
use vmux_contract::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};
#[cfg(test)]
use vmux_markdown::DocumentLink;
use vmux_markdown::LinkSyntax;
use vmux_path::{PathIdentity, ScopedPath};

#[cfg(test)]
use crate::KnowledgeResolvedLink;

struct RelativeLinkPath<'a>(&'a Path, &'a Path, &'a str);

impl From<RelativeLinkPath<'_>> for Option<PathBuf> {
    fn from(RelativeLinkPath(root, source, target): RelativeLinkPath<'_>) -> Self {
        let decoded = String::from(LinkText(target.trim()));
        let relative = Path::new(&decoded);
        if decoded.is_empty() || relative.is_absolute() {
            return None;
        }
        let base = PathBuf::from(PathIdentity::resolve(source))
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
        if !normalized.starts_with(root) {
            return None;
        }
        ScopedPath::resolve(root, &normalized)
            .ok()
            .map(PathBuf::from)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MarkdownLinkCandidates<'a> {
    pub(crate) root: &'a Path,
    pub(crate) source: &'a Path,
    pub(crate) target: &'a str,
}

impl From<MarkdownLinkCandidates<'_>> for Vec<PathBuf> {
    fn from(input: MarkdownLinkCandidates<'_>) -> Self {
        let Some(candidate) =
            Option::<PathBuf>::from(RelativeLinkPath(input.root, input.source, input.target))
        else {
            return Self::new();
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
}

#[derive(Clone, Copy)]
pub(crate) struct SafeLinkCandidate<'a>(
    pub(crate) &'a Path,
    pub(crate) &'a Path,
    pub(crate) LinkSyntax,
    pub(crate) &'a str,
);

impl From<SafeLinkCandidate<'_>> for Option<PathBuf> {
    fn from(SafeLinkCandidate(root, source, syntax, target): SafeLinkCandidate<'_>) -> Self {
        if syntax == LinkSyntax::Markdown {
            let mut path = Self::from(RelativeLinkPath(root, source, target))?;
            if path.extension().is_none() {
                path.set_extension("md");
            }
            return ScopedPath::resolve(root, &path).ok().map(PathBuf::from);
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
            PathBuf::from(PathIdentity::resolve(source))
                .parent()
                .unwrap_or(root)
                .to_path_buf()
        };
        let mut path = base.join(target);
        if path.extension().is_none() {
            path.set_extension("md");
        }
        ScopedPath::resolve(root, &path).ok().map(PathBuf::from)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FallbackLinkTitle<'a>(pub(crate) LinkSyntax, pub(crate) &'a str);

impl From<FallbackLinkTitle<'_>> for String {
    fn from(FallbackLinkTitle(syntax, text): FallbackLinkTitle<'_>) -> Self {
        if syntax == LinkSyntax::Markdown {
            Path::new(&Self::from(LinkText(text.trim())))
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| text.trim().to_string())
        } else {
            text.trim().to_string()
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LinkText<'a>(pub(crate) &'a str);

impl From<LinkText<'_>> for String {
    fn from(text: LinkText<'_>) -> Self {
        let bytes = text.0.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(high), Some(low)) = (
                    char::from(bytes[index + 1]).to_digit(16),
                    char::from(bytes[index + 2]).to_digit(16),
                )
            {
                decoded.push(((high << 4) | low) as u8);
                index += 3;
                continue;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
        String::from_utf8(decoded).unwrap_or_else(|_| text.0.to_string())
    }
}

#[cfg(test)]
pub(crate) struct NoteBlocks<'a>(pub(crate) &'a mut [NoteBlock]);

#[cfg(test)]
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
                        let parsed = DocumentLink::from(target.target.as_str());
                        let (note, anchor) = (parsed.note, parsed.anchor);
                        let resolved = resolve(LinkSyntax::Wiki, &note, anchor.as_deref());
                        target.path = resolved.path.to_string_lossy().into_owned();
                        target.line = resolved.line;
                        target.exists = resolved.exists;
                        if children.is_empty() && !resolved.title.is_empty() {
                            children.push(NoteInline::Text(resolved.title));
                        }
                    } else if let Ok(parsed) = DocumentLink::try_from((href.as_str(), false)) {
                        let (note, anchor) = (parsed.note, parsed.anchor);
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
