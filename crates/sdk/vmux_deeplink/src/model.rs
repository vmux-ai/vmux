use std::path::PathBuf;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::message::Message;
use url::Url;

use crate::platform::{DeepLinkPlatform, Host};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SchemeRole {
    #[default]
    Editor,
    Viewer,
    Shell,
    None,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UrlScheme {
    pub scheme: String,
    pub role: SchemeRole,
}

impl TryFrom<&str> for UrlScheme {
    type Error = DeepLinkError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        Self::try_from((raw, SchemeRole::default()))
    }
}

impl TryFrom<String> for UrlScheme {
    type Error = DeepLinkError;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::try_from(raw.as_str())
    }
}

impl TryFrom<(&str, SchemeRole)> for UrlScheme {
    type Error = DeepLinkError;

    fn try_from((raw, role): (&str, SchemeRole)) -> Result<Self, Self::Error> {
        let validated = ValidatedScheme::try_from(raw)?;
        Ok(Self {
            scheme: validated.0.to_ascii_lowercase(),
            role,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileAssociationSpec {
    pub extensions: Vec<String>,
    pub mime_types: Vec<String>,
    pub uti: Option<String>,
    pub description: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileAssociation {
    pub extensions: Vec<String>,
    pub mime_types: Vec<String>,
    pub uti: Option<String>,
    pub description: String,
}

impl TryFrom<FileAssociationSpec> for FileAssociation {
    type Error = DeepLinkError;

    fn try_from(spec: FileAssociationSpec) -> Result<Self, Self::Error> {
        if spec.extensions.is_empty() {
            return Err(DeepLinkError::ParseFailed(
                "file association requires at least one extension".to_string(),
            ));
        }
        let mut extensions = Vec::with_capacity(spec.extensions.len());
        for raw_ext in spec.extensions {
            let normalized = ValidatedExtension::try_from(raw_ext.as_str())?
                .0
                .to_ascii_lowercase();
            if !extensions.contains(&normalized) {
                extensions.push(normalized);
            }
        }
        let mut mime_types = Vec::with_capacity(spec.mime_types.len());
        for raw_mime in spec.mime_types {
            let trimmed = raw_mime.trim();
            if trimmed.is_empty()
                || !trimmed.contains('/')
                || trimmed.contains(';')
                || trimmed
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return Err(DeepLinkError::ParseFailed(format!(
                    "invalid MIME type: {raw_mime}"
                )));
            }
            let normalized = trimmed.to_ascii_lowercase();
            if !mime_types.contains(&normalized) {
                mime_types.push(normalized);
            }
        }
        let uti = match spec.uti {
            Some(raw_uti) => {
                let trimmed = raw_uti.trim();
                if trimmed.is_empty()
                    || trimmed
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control())
                {
                    return Err(DeepLinkError::ParseFailed(format!(
                        "invalid UTI: {raw_uti}"
                    )));
                }
                Some(trimmed.to_string())
            }
            None => None,
        };
        Ok(Self {
            extensions,
            mime_types,
            uti,
            description: spec.description,
        })
    }
}

impl TryFrom<&str> for FileAssociation {
    type Error = DeepLinkError;

    fn try_from(extension: &str) -> Result<Self, Self::Error> {
        Self::try_from(FileAssociationSpec {
            extensions: vec![extension.to_string()],
            mime_types: Vec::new(),
            uti: None,
            description: String::new(),
        })
    }
}

impl TryFrom<(&[&str], &str)> for FileAssociation {
    type Error = DeepLinkError;

    fn try_from((extensions, description): (&[&str], &str)) -> Result<Self, Self::Error> {
        Self::try_from(FileAssociationSpec {
            extensions: extensions.iter().map(|ext| (*ext).to_string()).collect(),
            mime_types: Vec::new(),
            uti: None,
            description: description.to_string(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeepLinkSource {
    #[default]
    CliArgv,
    OsLaunch,
    SingleInstanceIpc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLinkTarget {
    Url {
        scheme: String,
        raw: String,
        host: Option<String>,
        path: String,
        query_pairs: Vec<(String, String)>,
    },
    FilePath(PathBuf),
}

impl TryFrom<&str> for DeepLinkTarget {
    type Error = DeepLinkError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        if raw.chars().any(char::is_control) {
            return Err(DeepLinkError::ParseFailed(
                "deep link contains control characters".to_string(),
            ));
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DeepLinkError::ParseFailed("empty deep link".to_string()));
        }
        let bytes = trimmed.as_bytes();
        let is_windows_drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/');
        if is_windows_drive {
            return Ok(Self::FilePath(PathBuf::from(trimmed)));
        }
        if let Some((prefix, _)) = trimmed.split_once(':') {
            let has_path_delimiter = prefix
                .chars()
                .any(|ch| matches!(ch, '/' | '\\' | '?' | '#'));
            if !has_path_delimiter {
                let validated = ValidatedScheme::try_from(prefix)?;
                let scheme = validated.0.to_ascii_lowercase();
                let parsed = Url::parse(trimmed)
                    .map_err(|error| DeepLinkError::ParseFailed(error.to_string()))?;
                if scheme == "file" {
                    let path = match parsed.to_file_path() {
                        Ok(path) => path,
                        Err(()) => {
                            let raw_path = parsed.path();
                            if raw_path.is_empty() {
                                return Err(DeepLinkError::ParseFailed(
                                    "file URL has empty path".to_string(),
                                ));
                            }
                            PathBuf::from(raw_path)
                        }
                    };
                    return Ok(Self::FilePath(path));
                }
                let query_pairs = parsed
                    .query_pairs()
                    .map(|(key, value)| (key.into_owned(), value.into_owned()))
                    .collect();
                return Ok(Self::Url {
                    scheme,
                    raw: trimmed.to_string(),
                    host: parsed.host_str().map(str::to_string),
                    path: parsed.path().to_string(),
                    query_pairs,
                });
            }
        }
        Ok(Self::FilePath(PathBuf::from(trimmed)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeepLinkError {
    #[error("invalid URL scheme")]
    InvalidScheme,
    #[error("unregistered URL scheme: {0}")]
    UnregisteredScheme(String),
    #[error("unsupported file extension: {0}")]
    UnsupportedExtension(String),
    #[error("failed to parse deep link: {0}")]
    ParseFailed(String),
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkReceived {
    pub raw: String,
    pub source: DeepLinkSource,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkOpened {
    pub target: DeepLinkTarget,
    pub matched_entity: Entity,
    pub source: DeepLinkSource,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkRejected {
    pub raw: String,
    pub error: DeepLinkError,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArgvDeepLinks {
    pub items: Vec<DeepLinkReceived>,
}

impl ArgvDeepLinks {
    pub fn parse(args: &[String]) -> Self {
        Self {
            items: Host::extract_argv(args),
        }
    }

    pub fn from_current_process() -> Self {
        Self {
            items: Host::current_process_argv(),
        }
    }
}

impl From<&[String]> for ArgvDeepLinks {
    fn from(args: &[String]) -> Self {
        Self::parse(args)
    }
}

impl From<Vec<String>> for ArgvDeepLinks {
    fn from(args: Vec<String>) -> Self {
        Self::parse(&args)
    }
}

#[derive(Clone, Copy)]
struct ValidatedScheme<'a>(&'a str);

impl<'a> TryFrom<&'a str> for ValidatedScheme<'a> {
    type Error = DeepLinkError;

    fn try_from(raw: &'a str) -> Result<Self, Self::Error> {
        let mut chars = raw.chars();
        let Some(first) = chars.next() else {
            return Err(DeepLinkError::InvalidScheme);
        };
        if !first.is_ascii_alphabetic() {
            return Err(DeepLinkError::InvalidScheme);
        }
        for ch in chars {
            if !ch.is_ascii_alphanumeric() && !matches!(ch, '+' | '.' | '-') {
                return Err(DeepLinkError::InvalidScheme);
            }
        }
        Ok(Self(raw))
    }
}

#[derive(Clone, Copy)]
struct ValidatedExtension<'a>(&'a str);

impl<'a> TryFrom<&'a str> for ValidatedExtension<'a> {
    type Error = DeepLinkError;

    fn try_from(raw: &'a str) -> Result<Self, Self::Error> {
        let stripped = raw.trim().trim_start_matches('.');
        if stripped.is_empty()
            || stripped.ends_with('.')
            || stripped.contains("..")
            || !stripped
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '+' | '.'))
        {
            return Err(DeepLinkError::UnsupportedExtension(raw.to_string()));
        }
        Ok(Self(stripped))
    }
}
