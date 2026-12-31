use std::error::Error;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserUrlError {
    WhitespaceOrControl,
    InvalidUrl(String),
    UnsupportedScheme,
}

impl fmt::Display for BrowserUrlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WhitespaceOrControl => {
                formatter.write_str("browser URL contains whitespace or control characters")
            }
            Self::InvalidUrl(detail) => write!(formatter, "invalid browser URL: {detail}"),
            Self::UnsupportedScheme => formatter.write_str("browser URL must use HTTP or HTTPS"),
        }
    }
}

impl Error for BrowserUrlError {}

#[vmux_api::agent]
pub struct AgentOpenBrowser {
    pub url: String,
    pub source: Option<String>,
}

#[vmux_api::ui_event]
pub struct OpenExternalBrowserRequest {
    pub url: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct BrowserModalState {
    pub id: String,
    pub title: String,
    pub origin: String,
    pub icon: Option<String>,
}

#[vmux_api::ui_event]
pub struct BrowserModalBoundsRequest {
    pub id: String,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[vmux_api::ui_event]
pub struct BrowserModalCloseRequest {
    pub id: String,
}

pub struct Url(String);

impl TryFrom<&str> for Url {
    type Error = BrowserUrlError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.trim() != value || value.chars().any(char::is_control) {
            return Err(BrowserUrlError::WhitespaceOrControl);
        }
        let url = url::Url::parse(value)
            .map_err(|error| BrowserUrlError::InvalidUrl(error.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(BrowserUrlError::UnsupportedScheme);
        }
        Ok(Self(value.to_string()))
    }
}

impl FromStr for Url {
    type Err = BrowserUrlError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl AsRef<str> for Url {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Url {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_navigation_rejects_native_schemes_and_command_arguments() {
        for url in [
            "file:///etc/passwd",
            "vmux://sessions/",
            "javascript:alert(1)",
            "--args",
            " https://example.test/",
            "https://example.test/\n",
        ] {
            assert!(
                Url::try_from(url).is_err(),
                "unexpected browser URL: {url:?}"
            );
        }
    }
}
