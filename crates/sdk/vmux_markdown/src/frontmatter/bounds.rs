use std::ops::Range;

use pulldown_cmark::{Event, MetadataBlockKind, Parser, Tag};

use crate::Parser as MarkdownParser;

pub(super) struct FrontmatterBounds {
    pub(super) yaml_start: usize,
    pub(super) yaml_end: usize,
    pub(super) body_offset: usize,
    pub(super) block_range: Range<usize>,
}

impl TryFrom<&str> for FrontmatterBounds {
    type Error = ();

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let mut events = Parser::new_ext(source, MarkdownParser::BASE_OPTIONS).into_offset_iter();
        let (Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)), range) =
            events.next().ok_or(())?
        else {
            return Err(());
        };
        if range.start != 0 || range.end > source.len() {
            return Err(());
        }
        let block = source.get(range.start..range.end).ok_or(())?;
        let mut lines = block.split_inclusive('\n');
        let first = lines.next().ok_or(())?;
        if first.trim_end_matches(['\r', '\n']) != "---" {
            return Err(());
        }
        let yaml_start = first.len();
        let mut offset = yaml_start;
        let mut yaml_end = None;
        let mut closing_end = None;
        let mut closing_had_newline = false;
        for line in lines {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed == "---" || trimmed == "..." {
                yaml_end = Some(offset);
                closing_end = Some(offset + line.len());
                closing_had_newline = line.ends_with('\n');
                break;
            }
            offset += line.len();
        }
        let yaml_end = yaml_end.ok_or(())?;
        let mut body_offset = closing_end.ok_or(())?;
        if !closing_had_newline && let Some(rest) = source.get(body_offset..) {
            if rest.starts_with("\r\n") {
                body_offset += 2;
            } else if rest.starts_with('\n') {
                body_offset += 1;
            }
        }
        Ok(Self {
            yaml_start,
            yaml_end,
            body_offset,
            block_range: 0..body_offset,
        })
    }
}
