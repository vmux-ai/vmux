use std::path::{Component as PathComponent, Path, PathBuf};

use vmux_markdown::LinkSyntax;
use vmux_path::{PathIdentity, ScopedPath};

struct RelativeLinkPath<'a>(&'a Path, &'a Path, &'a str);

impl From<RelativeLinkPath<'_>> for Option<PathBuf> {
    fn from(RelativeLinkPath(root, source, target): RelativeLinkPath<'_>) -> Self {
        let decoded = String::from(LinkText(target.trim()));
        let relative = Path::new(&decoded);
        if decoded.is_empty() || relative.is_absolute() {
            return None;
        }
        let base = PathBuf::from(PathIdentity::from(source))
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
        ScopedPath::try_from((root, normalized.as_path()))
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
            return ScopedPath::try_from((root, path.as_path()))
                .ok()
                .map(PathBuf::from);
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
            PathBuf::from(PathIdentity::from(source))
                .parent()
                .unwrap_or(root)
                .to_path_buf()
        };
        let mut path = base.join(target);
        if path.extension().is_none() {
            path.set_extension("md");
        }
        ScopedPath::try_from((root, path.as_path()))
            .ok()
            .map(PathBuf::from)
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
