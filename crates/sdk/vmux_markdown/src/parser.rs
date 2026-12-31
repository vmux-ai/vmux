use std::path::{Path, PathBuf};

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

    pub const DOCUMENT: Self = Self(Self::DOCUMENT_OPTIONS);
    pub const PROSE: Self = Self(Self::BASE_OPTIONS);
}

impl TryFrom<&Path> for Parser {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .ok_or(())?;
        match extension.to_ascii_lowercase().as_str() {
            "md" | "markdown" | "mdx" => Ok(Self::DOCUMENT),
            _ => Err(()),
        }
    }
}

impl TryFrom<&PathBuf> for Parser {
    type Error = ();

    fn try_from(path: &PathBuf) -> Result<Self, Self::Error> {
        Self::try_from(path.as_path())
    }
}

impl From<(Parser, &str)> for Document {
    fn from((parser, source): (Parser, &str)) -> Self {
        Self::from((source, parser.0))
    }
}
