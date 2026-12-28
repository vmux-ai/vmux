use super::{LspOrigin, LspRequestOperation};
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
#[cfg(test)]
use vmux_contract::event::FileLine;
use vmux_contract::event::RefItem;

use bevy_ecs::prelude::*;

use super::{LspManager, LspPendingRequest, ReqKind};
use crate::platform::BoundedRegularFile;
use crate::rope::{LineCount, LineSlice, Rope};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LspLine(String);

impl LspLine {
    pub(crate) fn new(text: String) -> Self {
        Self(text.trim_end_matches(['\r', '\n']).to_string())
    }

    #[cfg(test)]
    pub(super) fn from_file_line(line: &FileLine) -> Self {
        Self::new(line.spans.iter().map(|span| span.text.as_str()).collect())
    }

    pub(super) fn from_rope(rope: &Rope, line: u32) -> Self {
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

    const MAX_PREVIEW_FILE_BYTES: u64 = 2 * 1024 * 1024;

    pub(crate) fn read(path: &Path, line: u32) -> Self {
        let Some(content) = BoundedRegularFile::try_from((path, Self::MAX_PREVIEW_FILE_BYTES))
            .ok()
            .and_then(|file| file.0)
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            return Self::default();
        };
        Self::new(
            content
                .lines()
                .nth(line as usize)
                .unwrap_or_default()
                .to_string(),
        )
    }

    pub(super) fn read_cached(
        cache: &mut HashMap<PathBuf, Option<String>>,
        path: &Path,
        line: u32,
    ) -> Self {
        let content = cache.entry(path.to_path_buf()).or_insert_with(|| {
            BoundedRegularFile::try_from((path, Self::MAX_PREVIEW_FILE_BYTES))
                .ok()
                .and_then(|file| file.0)
                .and_then(|bytes| String::from_utf8(bytes).ok())
        });
        let Some(text) = content.as_deref() else {
            return Self::default();
        };
        Self::new(
            text.lines()
                .nth(line as usize)
                .unwrap_or_default()
                .to_string(),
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

    pub(crate) fn as_str(&self) -> &str {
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

impl LspReferencesParser<'_> {
    pub(super) fn items(self) -> Vec<RefItem> {
        const MAX_REFERENCES: usize = 200;
        let mut cache = HashMap::new();
        let mut items = Vec::new();
        for (path, line, utf16_col) in super::dispatch::LspResponseDecoder(self.0)
            .parse_references()
            .into_iter()
            .take(MAX_REFERENCES)
        {
            let text = LspLine::read_cached(&mut cache, &path, line);
            let col = text.char_col(utf16_col);
            items.push(RefItem {
                display: super::dispatch::LspResponseDecoder::ref_display(&path, line),
                path: path.to_string_lossy().into_owned(),
                line,
                col,
                preview: text.as_str().trim().to_string(),
            });
        }
        items
    }
}

impl LspFoldsParser<'_> {
    pub(super) fn regions(self) -> Vec<crate::fold::FoldRegion> {
        self.0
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

impl LspManager<'_, '_> {
    pub(super) fn send_format(
        &self,
        entity: Entity,
        path: &Path,
        method: &str,
        extra: serde_json::Value,
    ) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let client = self.client(key)?;
        let root = key.root.clone();
        if !client.provides(method) {
            return None;
        }
        let mut params = serde_json::json!({
            "textDocument": { "uri": uri },
            "options": { "tabSize": 4, "insertSpaces": true },
        });
        if let (Some(obj), Some(ex)) = (params.as_object_mut(), extra.as_object()) {
            for (k, v) in ex {
                obj.insert(k.clone(), v.clone());
            }
        }
        let stamp = self.request_stamp(entity, path)?;
        let request = self.lookup.request(entity, path, method, params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind: ReqKind::Formatting {
                    path: path.to_path_buf(),
                    root,
                },
                stamp,
            },
            buffers: None,
        })
    }

    pub(crate) fn completion(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
        replace_from_col: u32,
    ) -> Option<LspPendingRequest> {
        self.send_doc_request(
            entity,
            path,
            "textDocument/completion",
            line,
            utf16_col,
            serde_json::json!({}),
            ReqKind::Completion {
                line,
                replace_from_col,
            },
        )
    }

    pub(crate) fn document_symbol(&self, entity: Entity, path: &Path) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let client = self.client(key)?;
        if !client.provides("textDocument/documentSymbol") {
            return None;
        }
        let params = serde_json::json!({ "textDocument": { "uri": uri } });
        let stamp = self.request_stamp(entity, path)?;
        let request = self
            .lookup
            .request(entity, path, "textDocument/documentSymbol", params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind: ReqKind::DocumentSymbol,
                stamp,
            },
            buffers: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsp_line_strips_crlf_cr_and_lf_for_utf16_and_char_columns() {
        let crlf = LspLine::new("let 😀 = 1;\r\n".to_string());
        assert_eq!(crlf.as_str(), "let 😀 = 1;");
        assert_eq!(crlf.utf16_col(u32::MAX), 11);
        assert_eq!(crlf.char_col(11), 10);
        assert_eq!(crlf.char_col(99), 10);

        let cr = LspLine::new("abc\r".to_string());
        assert_eq!(cr.as_str(), "abc");
        assert_eq!(cr.utf16_col(u32::MAX), 3);

        let rope = Rope::from("first\r\nlet 🦀 = 2;\r\n");
        let line0 = LspLine::from_rope(&rope, 0);
        let line1 = LspLine::from_rope(&rope, 1);
        assert_eq!(line0.as_str(), "first");
        assert_eq!(line0.utf16_col(u32::MAX), 5);
        assert_eq!(line1.as_str(), "let 🦀 = 2;");
        assert_eq!(line1.utf16_col(5), 6);
        assert_eq!(line1.char_col(6), 5);
        assert_eq!(line1.utf16_col(u32::MAX), 11);
    }

    #[test]
    fn lsp_line_read_strips_crlf_from_disk_files() {
        let temp = vmux_test::TestTempDir::new("vmux-ed-c-host-lsp-manager-lines").unwrap();
        let file = temp.path().join("crlf.rs");
        std::fs::write(&file, "fn a() {}\r\nlet 😀 = 1;\r\n").unwrap();
        let line0 = LspLine::read(&file, 0);
        let line1 = LspLine::read(&file, 1);
        assert_eq!(line0.as_str(), "fn a() {}");
        assert_eq!(line1.as_str(), "let 😀 = 1;");
        assert_eq!(line1.utf16_col(u32::MAX), 11);
        assert_eq!(line1.char_col(9), 8);
    }
}
