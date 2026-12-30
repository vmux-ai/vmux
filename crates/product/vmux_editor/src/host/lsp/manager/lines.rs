use super::LspOrigin;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use vmux_contract::event::FileLine;
use vmux_contract::event::RefItem;

use bevy_ecs::prelude::*;

use crate::platform::BoundedRegularFile;
use crate::rope::{LineCount, LineSlice, Rope};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LspLine(String);

impl LspLine {
    pub(crate) const MAX_PREVIEW_FILE_BYTES: u64 = 2 * 1024 * 1024;
}

impl From<String> for LspLine {
    fn from(text: String) -> Self {
        Self(text.trim_end_matches(['\r', '\n']).to_string())
    }
}

impl From<(&Rope, u32)> for LspLine {
    fn from((rope, line): (&Rope, u32)) -> Self {
        let line = line as usize;
        if line >= LineCount::from(rope).0 {
            return Self::default();
        }
        Self(
            LineSlice::from((rope, line))
                .0
                .into_iter()
                .filter(|character| *character != '\n' && *character != '\r')
                .collect(),
        )
    }
}

impl From<(&Path, u32)> for LspLine {
    fn from((path, line): (&Path, u32)) -> Self {
        let Some(content) = BoundedRegularFile::try_from((path, Self::MAX_PREVIEW_FILE_BYTES))
            .ok()
            .and_then(|file| file.0)
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            return Self::default();
        };
        Self::from(
            content
                .lines()
                .nth(line as usize)
                .unwrap_or_default()
                .to_string(),
        )
    }
}

#[cfg(test)]
impl LspLine {
    pub(super) fn from_file_line(line: &FileLine) -> Self {
        Self::from(
            line.spans
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>(),
        )
    }

    pub(crate) fn char_col(&self, utf16_col: u32) -> u32 {
        let mut utf16 = 0u32;
        let mut chars = 0u32;
        for character in self.0.chars() {
            if utf16 >= utf16_col {
                return chars;
            }
            utf16 += character.len_utf16() as u32;
            chars += 1;
        }
        chars
    }

    pub(crate) fn utf16_col(&self, char_col: u32) -> u32 {
        self.0
            .chars()
            .take(char_col as usize)
            .map(|character| character.len_utf16() as u32)
            .sum()
    }
}

impl AsRef<str> for LspLine {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<LspLine> for String {
    fn from(line: LspLine) -> Self {
        line.0
    }
}

#[derive(Message)]
pub struct LspFolds {
    pub entity: Entity,
    pub path: PathBuf,
    pub regions: Vec<crate::fold::FoldRegion>,
    pub origin: Option<LspOrigin>,
}

pub(super) struct LspFoldsParser<'a>(pub(super) &'a serde_json::Value);

pub(super) struct LspReferencesParser<'a>(pub(super) &'a serde_json::Value);

impl From<LspReferencesParser<'_>> for Vec<RefItem> {
    fn from(parser: LspReferencesParser<'_>) -> Self {
        const MAX_REFERENCES: usize = 200;
        let mut cache: HashMap<PathBuf, Option<String>> = HashMap::new();
        let mut items = Vec::new();
        for (path, line, utf16_col) in
            Vec::<(PathBuf, u32, u32)>::from(super::dispatch::LspResponseDecoder(parser.0))
                .into_iter()
                .take(MAX_REFERENCES)
        {
            let content = cache.entry(path.clone()).or_insert_with(|| {
                BoundedRegularFile::try_from((path.as_path(), LspLine::MAX_PREVIEW_FILE_BYTES))
                    .ok()
                    .and_then(|file| file.0)
                    .and_then(|bytes| String::from_utf8(bytes).ok())
            });
            let text = match content.as_deref() {
                Some(text) => LspLine::from(
                    text.lines()
                        .nth(line as usize)
                        .unwrap_or_default()
                        .to_string(),
                ),
                None => LspLine::default(),
            };
            let mut utf16 = 0u32;
            let mut col = 0u32;
            for character in text.as_ref().chars() {
                if utf16 >= utf16_col {
                    break;
                }
                utf16 += character.len_utf16() as u32;
                col += 1;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            items.push(RefItem {
                display: format!("{}:{}", name, line + 1),
                path: path.to_string_lossy().into_owned(),
                line,
                col,
                preview: text.as_ref().trim().to_string(),
            });
        }
        items
    }
}

impl From<LspFoldsParser<'_>> for Vec<crate::fold::FoldRegion> {
    fn from(parser: LspFoldsParser<'_>) -> Self {
        parser
            .0
            .as_array()
            .map(|ranges| {
                ranges
                    .iter()
                    .filter_map(|range| {
                        let start = range.get("startLine")?.as_u64()? as u32;
                        let end = range.get("endLine")?.as_u64()? as u32;
                        (end > start).then_some(crate::fold::FoldRegion { start, end })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn lsp_line_strips_crlf_cr_and_lf_for_utf16_and_char_columns() {
        let crlf = LspLine::from("let 😀 = 1;\r\n".to_string());
        assert_eq!(crlf.as_ref(), "let 😀 = 1;");
        assert_eq!(crlf.utf16_col(u32::MAX), 11);
        assert_eq!(crlf.char_col(11), 10);
        assert_eq!(crlf.char_col(99), 10);

        let cr = LspLine::from("abc\r".to_string());
        assert_eq!(cr.as_ref(), "abc");
        assert_eq!(cr.utf16_col(u32::MAX), 3);

        let rope = Rope::from("first\r\nlet 🦀 = 2;\r\n");
        let line0 = LspLine::from((&rope, 0));
        let line1 = LspLine::from((&rope, 1));
        assert_eq!(line0.as_ref(), "first");
        assert_eq!(line0.utf16_col(u32::MAX), 5);
        assert_eq!(line1.as_ref(), "let 🦀 = 2;");
        assert_eq!(line1.utf16_col(5), 6);
        assert_eq!(line1.char_col(6), 5);
        assert_eq!(line1.utf16_col(u32::MAX), 11);
    }

    #[test]
    fn lsp_line_read_strips_crlf_from_disk_files() {
        let temp = vmux_test::TempDir::new("vmux-ed-c-host-lsp-manager-lines").unwrap();
        let file = temp.path().join("crlf.rs");
        fs::write(&file, "fn a() {}\r\nlet 😀 = 1;\r\n").unwrap();
        let line0 = LspLine::from((file.as_path(), 0));
        let line1 = LspLine::from((file.as_path(), 1));
        assert_eq!(line0.as_ref(), "fn a() {}");
        assert_eq!(line1.as_ref(), "let 😀 = 1;");
        assert_eq!(line1.utf16_col(u32::MAX), 11);
        assert_eq!(line1.char_col(9), 8);
    }
}
