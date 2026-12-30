use std::error::Error;
use std::fmt;

use url::Url;

pub const MAX_DEEP_LINK_PROMPT_BYTES: usize = 4096;
pub const MAX_DEEP_LINK_URL_BYTES: usize = 2048;

const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ws",
    "wss",
    "ftp",
    "file",
    "data",
    "mailto",
    "about",
    "blob",
    "javascript",
];

const ALLOWED_INTERNAL_HOSTS: &[&str] = &[
    "debug",
    "git",
    "history",
    "http",
    "knowledge",
    "layout",
    "projects",
    "sessions",
    "settings",
    "shortcuts",
    "simulator",
    "spaces",
    "sql",
    "start",
    "tasks",
    "team",
    "terminal",
    "tools",
    "ui",
    "vault",
    "vm",
    "workflows",
];

#[vmux_api::contract(Eq)]
pub enum DeepLinkIntent {
    RunPrompt {
        prompt: String,
        url: Option<String>,
        workflow: Option<String>,
        agent: Option<String>,
    },
    OpenUrl {
        url: String,
    },
    OpenPage {
        url: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeepLinkUrl<'a> {
    pub intent: &'a DeepLinkIntent,
    pub scheme: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLinkError {
    InvalidScheme,
    UnsupportedRoute,
    MissingPrompt,
    PromptTooLong,
    InvalidControlChar,
    MissingUrl,
    InvalidTargetUrl,
}

impl fmt::Display for DeepLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScheme => f.write_str("unexpected deep-link URL scheme"),
            Self::UnsupportedRoute => f.write_str("unsupported deep-link route"),
            Self::MissingPrompt => {
                f.write_str("deep-link run route requires a non-empty prompt parameter")
            }
            Self::PromptTooLong => f.write_str("deep-link prompt exceeds 4 KB limit"),
            Self::InvalidControlChar => {
                f.write_str("deep-link parameter contains control characters")
            }
            Self::MissingUrl => f.write_str("deep-link open route requires a url parameter"),
            Self::InvalidTargetUrl => {
                f.write_str("deep-link target URL must be http:// or https://")
            }
        }
    }
}

impl Error for DeepLinkError {}

impl TryFrom<(&str, &str)> for DeepLinkIntent {
    type Error = DeepLinkError;

    fn try_from((raw, scheme): (&str, &str)) -> Result<Self, Self::Error> {
        let scheme =
            String::try_from(CustomScheme(scheme)).map_err(|_| DeepLinkError::InvalidScheme)?;
        let trimmed = raw.trim();
        let rest = trimmed
            .split_once("://")
            .and_then(|(found, rest)| found.eq_ignore_ascii_case(&scheme).then_some(rest))
            .ok_or(DeepLinkError::InvalidScheme)?;
        let (path_part, query_part) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let route = path_part.trim_matches('/').to_ascii_lowercase();
        let params = Vec::<(String, String)>::from(DeepLinkQuery(query_part.unwrap_or("")));
        let find_param = |name: &str| {
            params
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let validate_identifier = |value: String| -> Result<String, DeepLinkError> {
            if value.len() > 128 || value.chars().any(char::is_control) {
                return Err(DeepLinkError::InvalidControlChar);
            }
            Ok(value)
        };
        match route.as_str() {
            "run" => {
                let prompt = find_param("prompt").ok_or(DeepLinkError::MissingPrompt)?;
                if prompt.len() > MAX_DEEP_LINK_PROMPT_BYTES {
                    return Err(DeepLinkError::PromptTooLong);
                }
                if prompt
                    .chars()
                    .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
                {
                    return Err(DeepLinkError::InvalidControlChar);
                }
                let url = match find_param("url") {
                    Some(raw_url) => Some(String::try_from(HttpDeepLink(&raw_url))?),
                    None => None,
                };
                let workflow = find_param("workflow")
                    .map(validate_identifier)
                    .transpose()?;
                let agent = find_param("agent").map(validate_identifier).transpose()?;
                Ok(Self::RunPrompt {
                    prompt,
                    url,
                    workflow,
                    agent,
                })
            }
            "open" => {
                let raw_url = find_param("url").ok_or(DeepLinkError::MissingUrl)?;
                let url = String::try_from(HttpDeepLink(&raw_url))?;
                Ok(Self::OpenUrl { url })
            }
            _ => {
                let url = String::try_from(InternalPageDeepLink {
                    rest,
                    scheme: &scheme,
                })?;
                Ok(Self::OpenPage { url })
            }
        }
    }
}

impl fmt::Display for DeepLinkUrl<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let write_encoded = |f: &mut fmt::Formatter<'_>, raw: &str| -> fmt::Result {
            const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
            for byte in raw.bytes() {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                    write!(f, "{}", byte as char)?;
                } else {
                    write!(
                        f,
                        "%{}{}",
                        DIGITS[(byte >> 4) as usize] as char,
                        DIGITS[(byte & 0x0f) as usize] as char
                    )?;
                }
            }
            Ok(())
        };
        let scheme = self.scheme.trim().to_ascii_lowercase();
        match self.intent {
            DeepLinkIntent::RunPrompt {
                prompt,
                url,
                workflow,
                agent,
            } => {
                write!(f, "{scheme}://run?prompt=")?;
                write_encoded(f, prompt)?;
                if let Some(url) = url {
                    f.write_str("&url=")?;
                    write_encoded(f, url)?;
                }
                if let Some(workflow) = workflow {
                    f.write_str("&workflow=")?;
                    write_encoded(f, workflow)?;
                }
                if let Some(agent) = agent {
                    f.write_str("&agent=")?;
                    write_encoded(f, agent)?;
                }
                Ok(())
            }
            DeepLinkIntent::OpenUrl { url } => {
                write!(f, "{scheme}://open?url=")?;
                write_encoded(f, url)
            }
            DeepLinkIntent::OpenPage { url } => f.write_str(url),
        }
    }
}

struct CustomScheme<'a>(&'a str);

impl TryFrom<CustomScheme<'_>> for String {
    type Error = ();

    fn try_from(value: CustomScheme<'_>) -> Result<Self, Self::Error> {
        let scheme = value.0.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !RESERVED_SCHEMES.contains(&scheme.as_str());
        valid.then_some(scheme).ok_or(())
    }
}

struct DeepLinkQuery<'a>(&'a str);

impl From<DeepLinkQuery<'_>> for Vec<(String, String)> {
    fn from(input: DeepLinkQuery<'_>) -> Self {
        let query = input.0.split('#').next().unwrap_or(input.0);
        let mut pairs = Self::new();
        for part in query.split('&') {
            if part.is_empty() {
                continue;
            }
            let (key, value) = match part.split_once('=') {
                Some((k, v)) => (
                    String::from(PercentCodec {
                        raw: k,
                        plus_as_space: true,
                    }),
                    String::from(PercentCodec {
                        raw: v,
                        plus_as_space: true,
                    }),
                ),
                None => (
                    String::from(PercentCodec {
                        raw: part,
                        plus_as_space: true,
                    }),
                    String::new(),
                ),
            };
            pairs.push((key, value));
        }
        pairs
    }
}

struct HttpDeepLink<'a>(&'a str);

impl TryFrom<HttpDeepLink<'_>> for String {
    type Error = DeepLinkError;

    fn try_from(input: HttpDeepLink<'_>) -> Result<Self, Self::Error> {
        if input.0.len() > MAX_DEEP_LINK_URL_BYTES
            || input
                .0
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err(DeepLinkError::InvalidTargetUrl);
        }
        let parsed = Url::parse(input.0).map_err(|_| DeepLinkError::InvalidTargetUrl)?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.has_host()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(DeepLinkError::InvalidTargetUrl);
        }
        Ok(input.0.to_string())
    }
}

struct InternalPageDeepLink<'a> {
    rest: &'a str,
    scheme: &'a str,
}

impl TryFrom<InternalPageDeepLink<'_>> for String {
    type Error = DeepLinkError;

    fn try_from(input: InternalPageDeepLink<'_>) -> Result<Self, Self::Error> {
        if input.rest.len() + input.scheme.len() + 3 > MAX_DEEP_LINK_URL_BYTES {
            return Err(DeepLinkError::InvalidTargetUrl);
        }
        if input.rest.chars().any(char::is_control) {
            return Err(DeepLinkError::InvalidControlChar);
        }
        let authority_and_path = input.rest.split(['?', '#']).next().unwrap_or(input.rest);
        if authority_and_path.contains('\\') {
            return Err(DeepLinkError::InvalidTargetUrl);
        }
        let (raw_host, path) = match authority_and_path.split_once('/') {
            Some((host, path)) => (host, path),
            None => (authority_and_path, ""),
        };
        let host = raw_host.to_ascii_lowercase();
        if !ALLOWED_INTERNAL_HOSTS.contains(&host.as_str()) {
            return Err(DeepLinkError::UnsupportedRoute);
        }
        for segment in path.split('/') {
            let decoded = Self::from(PercentCodec {
                raw: segment,
                plus_as_space: false,
            });
            if decoded.chars().any(char::is_control) {
                return Err(DeepLinkError::InvalidControlChar);
            }
            if matches!(decoded.as_str(), "." | "..")
                || decoded.contains('/')
                || decoded.contains('\\')
            {
                return Err(DeepLinkError::InvalidTargetUrl);
            }
        }
        let suffix = input.rest.get(raw_host.len()..).unwrap_or_default();
        if let Some(rest) = input.rest.get(authority_and_path.len()..)
            && Self::from(PercentCodec {
                raw: rest,
                plus_as_space: false,
            })
            .chars()
            .any(char::is_control)
        {
            return Err(DeepLinkError::InvalidControlChar);
        }
        let normalized = if suffix.is_empty() {
            format!("{}://{host}/", input.scheme)
        } else if suffix.starts_with('?') || suffix.starts_with('#') {
            format!("{}://{host}/{suffix}", input.scheme)
        } else {
            format!("{}://{host}{suffix}", input.scheme)
        };
        let parsed = Url::parse(&normalized).map_err(|_| DeepLinkError::InvalidTargetUrl)?;
        if !parsed.scheme().eq_ignore_ascii_case(input.scheme)
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
        {
            return Err(DeepLinkError::InvalidTargetUrl);
        }
        Ok(normalized)
    }
}

struct PercentCodec<'a> {
    raw: &'a str,
    plus_as_space: bool,
}

impl From<PercentCodec<'_>> for String {
    fn from(codec: PercentCodec<'_>) -> Self {
        let hex_value = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        };
        let bytes = codec.raw.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if codec.plus_as_space && bytes[i] == b'+' {
                out.push(b' ');
                i += 1;
            } else if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
            {
                out.push((hi << 4) | lo);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        Self::from_utf8_lossy(&out).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_prompt_roundtrips_with_optional_fields_and_utf8() {
        let intent = DeepLinkIntent::RunPrompt {
            prompt: "Compare 14-inch laptops under 2000€ & save notes".to_string(),
            url: Some("https://vmux.ai/use-cases#shopping".to_string()),
            workflow: Some("page-note".to_string()),
            agent: Some("claude".to_string()),
        };
        for scheme in ["vmux", "myapp"] {
            let encoded = DeepLinkUrl {
                intent: &intent,
                scheme,
            }
            .to_string();
            assert!(encoded.starts_with(&format!("{scheme}://run?prompt=")));
            assert_eq!(
                DeepLinkIntent::try_from((encoded.as_str(), scheme)),
                Ok(intent.clone())
            );
        }
    }

    #[test]
    fn open_url_accepts_http_and_rejects_unsafe_schemes() {
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://open?url=https%3A%2F%2Fvmux.ai%2Fdocs", "vmux")),
            Ok(DeepLinkIntent::OpenUrl {
                url: "https://vmux.ai/docs".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://open?url=file%3A%2F%2F%2Fetc%2Fpasswd", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://open?url=javascript%3Aalert(1)", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
    }

    #[test]
    fn rejects_invalid_scheme_missing_prompt_oversized_and_control_chars() {
        assert_eq!(
            DeepLinkIntent::try_from(("https://vmux.ai/run?prompt=hi", "vmux")),
            Err(DeepLinkError::InvalidScheme)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("other://debug/", "myapp")),
            Err(DeepLinkError::InvalidScheme)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("https://run?prompt=hi", "https")),
            Err(DeepLinkError::InvalidScheme)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://run?prompt=%20%20", "vmux")),
            Err(DeepLinkError::MissingPrompt)
        );
        let huge = format!(
            "vmux://run?prompt={}",
            "a".repeat(MAX_DEEP_LINK_PROMPT_BYTES + 1)
        );
        assert_eq!(
            DeepLinkIntent::try_from((huge.as_str(), "vmux")),
            Err(DeepLinkError::PromptTooLong)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://run?prompt=hello%00world", "vmux")),
            Err(DeepLinkError::InvalidControlChar)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://exec?cmd=rm", "vmux")),
            Err(DeepLinkError::UnsupportedRoute)
        );
    }

    #[test]
    fn open_page_accepts_allowlisted_internal_routes_and_rejects_traversal() {
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://debug/", "vmux")),
            Ok(DeepLinkIntent::OpenPage {
                url: "vmux://debug/".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::try_from(("MYAPP://UI", "myapp")),
            Ok(DeepLinkIntent::OpenPage {
                url: "myapp://ui/".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::try_from(("VMUX://UI", "vmux")),
            Ok(DeepLinkIntent::OpenPage {
                url: "vmux://ui/".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://vm/docker/containers", "vmux")),
            Ok(DeepLinkIntent::OpenPage {
                url: "vmux://vm/docker/containers".to_string()
            })
        );
        for route in [
            "vmux://git/",
            "vmux://http/",
            "vmux://projects/",
            "vmux://sql/",
            "vmux://tasks/",
        ] {
            assert_eq!(
                DeepLinkIntent::try_from((route, "vmux")),
                Ok(DeepLinkIntent::OpenPage {
                    url: route.to_string()
                })
            );
        }
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://debug/../secret", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://debug/%2e%2e/secret", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://debug/..\\secret", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://settings?x=1", "vmux")),
            Ok(DeepLinkIntent::OpenPage {
                url: "vmux://settings/?x=1".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::try_from((
                "vmux://open?url=https%3A%2F%2Fuser%3Apass%40example.com",
                "vmux"
            )),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://open?url=https%3A%2F%2F%20%20", "vmux")),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::try_from(("vmux://unknown/", "vmux")),
            Err(DeepLinkError::UnsupportedRoute)
        );
    }
}
