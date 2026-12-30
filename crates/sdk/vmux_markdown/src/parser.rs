use std::path::Path;

use pulldown_cmark::Options;

use crate::Document;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parser(Options);

impl Parser {
    pub const BASE_OPTIONS: Options = Options::ENABLE_TABLES
        .union(Options::ENABLE_TASKLISTS)
        .union(Options::ENABLE_STRIKETHROUGH)
        .union(Options::ENABLE_FOOTNOTES)
        .union(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);

    pub const DOCUMENT_OPTIONS: Options = Self::BASE_OPTIONS.union(Options::ENABLE_WIKILINKS);

    pub fn parse_document(source: &str) -> Document {
        Document::from((Self(Self::DOCUMENT_OPTIONS), source))
    }

    pub fn parse_prose(source: &str) -> Document {
        Document::from((Self(Self::BASE_OPTIONS), source))
    }

    pub fn supports_path(path: &Path) -> bool {
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            return false;
        };
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdx"
        )
    }
}

impl From<(Parser, &str)> for Document {
    fn from((parser, source): (Parser, &str)) -> Self {
        Self::from((source, parser.0))
    }
}
