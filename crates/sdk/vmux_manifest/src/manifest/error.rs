use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestError {
    InvalidRon(String),
    ValidationFailed(String),
    MissingAssetHost { page_url: String },
    InvalidPageIcon { page_url: String, detail: String },
    InvalidTool(String),
    InvalidWorkflow(String),
    InvalidDemo(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRon(detail)
            | Self::ValidationFailed(detail)
            | Self::InvalidTool(detail)
            | Self::InvalidWorkflow(detail)
            | Self::InvalidDemo(detail) => formatter.write_str(detail),
            Self::MissingAssetHost { page_url } => {
                write!(formatter, "page {page_url} requires an asset host")
            }
            Self::InvalidPageIcon { page_url, detail } => {
                write!(formatter, "invalid page icon for {page_url}: {detail}")
            }
        }
    }
}

impl Error for ManifestError {}
