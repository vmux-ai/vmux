use std::collections::HashSet;
use std::io;
use std::path::{Component as PathComponent, Path, PathBuf};

use vmux_markdown::{DocumentLink, LinkSyntax};

pub(crate) struct RenameIo;

impl RenameIo {
    pub(crate) fn plan_link_rewrite(
        link: &DocumentLink,
        root: &Path,
        new_source: &Path,
        destination: &Path,
        source: &str,
        post_paths: &HashSet<PathBuf>,
    ) -> Option<(usize, usize, String, String)> {
        match link.syntax {
            LinkSyntax::Wiki => {
                let mut relative = destination
                    .strip_prefix(root)
                    .unwrap_or(destination)
                    .to_path_buf();
                relative.set_extension("");
                let note = relative.to_string_lossy().replace('\\', "/");
                let mut text = String::new();
                if link.embed {
                    text.push('!');
                }
                text.push_str("[[");
                text.push_str(&note);
                if let Some(anchor) = &link.anchor {
                    text.push('#');
                    text.push_str(anchor);
                }
                if let Some(label) = &link.label {
                    text.push('|');
                    text.push_str(label);
                }
                text.push_str("]]");
                let expected = source.get(link.start..link.end)?.to_string();
                (expected != text).then_some((link.start, link.end, text, expected))
            }
            LinkSyntax::Markdown => {
                if link.destination_start >= link.destination_end
                    || link.destination_end > source.len()
                {
                    return None;
                }
                let expected = source
                    .get(link.destination_start..link.destination_end)?
                    .to_string();
                let source_dir = new_source.parent().unwrap_or(root);
                let mut relative = Self::relative_path(source_dir, destination);
                let strip_extension = Path::new(&link.note).extension().is_none()
                    && !Self::extensionless_collides(destination, post_paths);
                if strip_extension {
                    relative.set_extension("");
                }
                let mut rendered = relative.to_string_lossy().replace('\\', "/");
                if link.note.starts_with("./") && !rendered.starts_with("../") {
                    rendered = format!("./{rendered}");
                }
                let bracketed = link.destination_start > 0
                    && source.as_bytes().get(link.destination_start - 1) == Some(&b'<');
                if !bracketed {
                    rendered = rendered.replace(' ', "%20");
                }
                if let Some(anchor) = &link.anchor {
                    rendered.push('#');
                    rendered.push_str(anchor);
                }
                (expected != rendered).then_some((
                    link.destination_start,
                    link.destination_end,
                    rendered,
                    expected,
                ))
            }
        }
    }

    pub(crate) fn apply(
        source: &Path,
        replacements: &[(usize, usize, &str, &str)],
    ) -> io::Result<()> {
        if std::fs::symlink_metadata(source)?.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "knowledge note cannot be a symlink",
            ));
        }
        let mut text = super::vault::VaultIo::read_regular_text(source, 16 * 1024 * 1024)?;
        let mut ordered: Vec<(usize, usize, &str, &str)> = replacements.to_vec();
        ordered.sort_by_key(|replacement| std::cmp::Reverse(replacement.0));
        for (start, end, expected, replacement) in ordered {
            if text.get(start..end) != Some(expected) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Knowledge note changed before its link rewrite",
                ));
            }
            text.replace_range(start..end, replacement);
        }
        vmux_path::AtomicFile::write(source, text.as_bytes())
    }

    fn extensionless_collides(destination: &Path, post_paths: &HashSet<PathBuf>) -> bool {
        let Some(ext) = destination.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        for candidate in ["md", "markdown", "mdx"] {
            if candidate.eq_ignore_ascii_case(ext) {
                break;
            }
            let mut shadowed = destination.to_path_buf();
            shadowed.set_extension(candidate);
            if post_paths.contains(&shadowed) {
                return true;
            }
        }
        false
    }

    fn relative_path(from_dir: &Path, to_file: &Path) -> PathBuf {
        let from_parts: Vec<_> = from_dir.components().collect();
        let to_parts: Vec<_> = to_file.components().collect();
        let mut common = 0;
        while common < from_parts.len()
            && common < to_parts.len()
            && from_parts[common] == to_parts[common]
        {
            common += 1;
        }
        let mut relative = PathBuf::new();
        for _ in common..from_parts.len() {
            relative.push(PathComponent::ParentDir);
        }
        for part in &to_parts[common..] {
            relative.push(part);
        }
        relative
    }
}
