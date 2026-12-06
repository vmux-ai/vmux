use std::fmt;

pub const MAX_DEEP_LINK_PROMPT_BYTES: usize = 4096;
pub const MAX_DEEP_LINK_URL_BYTES: usize = 2048;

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
            Self::InvalidScheme => f.write_str("expected vmux:// URL scheme"),
            Self::UnsupportedRoute => f.write_str("unsupported vmux:// deep-link route"),
            Self::MissingPrompt => f.write_str("vmux://run requires a non-empty prompt parameter"),
            Self::PromptTooLong => f.write_str("deep-link prompt exceeds 4 KB limit"),
            Self::InvalidControlChar => {
                f.write_str("deep-link parameter contains control characters")
            }
            Self::MissingUrl => f.write_str("vmux://open requires a url parameter"),
            Self::InvalidTargetUrl => {
                f.write_str("deep-link target URL must be http:// or https://")
            }
        }
    }
}

impl std::error::Error for DeepLinkError {}

impl DeepLinkIntent {
    pub fn parse(raw: &str) -> Result<Self, DeepLinkError> {
        let trimmed = raw.trim();
        let rest = strip_vmux_scheme(trimmed).ok_or(DeepLinkError::InvalidScheme)?;
        let (path_part, query_part) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let route = path_part.trim_matches('/').to_ascii_lowercase();
        let params = parse_query(query_part.unwrap_or(""));
        match route.as_str() {
            "run" => {
                let prompt = params
                    .iter()
                    .find(|(key, _)| key == "prompt")
                    .map(|(_, value)| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .ok_or(DeepLinkError::MissingPrompt)?;
                validate_prompt(&prompt)?;
                let url = match find_param(&params, "url") {
                    Some(raw_url) => Some(validate_http_url(&raw_url)?),
                    None => None,
                };
                let workflow = find_param(&params, "workflow")
                    .map(|value| validate_identifier(&value))
                    .transpose()?;
                let agent = find_param(&params, "agent")
                    .map(|value| validate_identifier(&value))
                    .transpose()?;
                Ok(Self::RunPrompt {
                    prompt,
                    url,
                    workflow,
                    agent,
                })
            }
            "open" => {
                let raw_url = find_param(&params, "url").ok_or(DeepLinkError::MissingUrl)?;
                let url = validate_http_url(&raw_url)?;
                Ok(Self::OpenUrl { url })
            }
            _ => Err(DeepLinkError::UnsupportedRoute),
        }
    }

    pub fn to_url(&self) -> String {
        match self {
            Self::RunPrompt {
                prompt,
                url,
                workflow,
                agent,
            } => {
                let mut out = format!("vmux://run?prompt={}", percent_encode(prompt));
                if let Some(url) = url {
                    out.push_str("&url=");
                    out.push_str(&percent_encode(url));
                }
                if let Some(workflow) = workflow {
                    out.push_str("&workflow=");
                    out.push_str(&percent_encode(workflow));
                }
                if let Some(agent) = agent {
                    out.push_str("&agent=");
                    out.push_str(&percent_encode(agent));
                }
                out
            }
            Self::OpenUrl { url } => format!("vmux://open?url={}", percent_encode(url)),
        }
    }
}

fn strip_vmux_scheme(raw: &str) -> Option<&str> {
    let prefix = raw.get(..7)?;
    if prefix.eq_ignore_ascii_case("vmux://") {
        raw.get(7..)
    } else {
        None
    }
}

fn find_param(params: &[(String, String)], name: &str) -> Option<String> {
    params
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn validate_prompt(prompt: &str) -> Result<(), DeepLinkError> {
    if prompt.len() > MAX_DEEP_LINK_PROMPT_BYTES {
        return Err(DeepLinkError::PromptTooLong);
    }
    if prompt
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err(DeepLinkError::InvalidControlChar);
    }
    Ok(())
}

fn validate_identifier(value: &str) -> Result<String, DeepLinkError> {
    if value.len() > 128 || value.chars().any(char::is_control) {
        return Err(DeepLinkError::InvalidControlChar);
    }
    Ok(value.to_string())
}

fn validate_http_url(raw: &str) -> Result<String, DeepLinkError> {
    if raw.len() > MAX_DEEP_LINK_URL_BYTES || raw.chars().any(char::is_control) {
        return Err(DeepLinkError::InvalidTargetUrl);
    }
    let lowered = raw.to_ascii_lowercase();
    let rest = if let Some(rest) = lowered.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lowered.strip_prefix("http://") {
        rest
    } else {
        return Err(DeepLinkError::InvalidTargetUrl);
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err(DeepLinkError::InvalidTargetUrl);
    }
    Ok(raw.to_string())
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    let query = query.split('#').next().unwrap_or(query);
    let mut pairs = Vec::new();
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (key, value) = match part.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(part), String::new()),
        };
        pairs.push((key, value));
    }
    pairs
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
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
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let digits = b"0123456789ABCDEF";
            out.push(digits[(byte >> 4) as usize] as char);
            out.push(digits[(byte & 0x0f) as usize] as char);
        }
    }
    out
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
        let encoded = intent.to_url();
        assert!(encoded.starts_with("vmux://run?prompt="));
        assert_eq!(DeepLinkIntent::parse(&encoded), Ok(intent));
    }

    #[test]
    fn open_url_accepts_http_and_rejects_unsafe_schemes() {
        assert_eq!(
            DeepLinkIntent::parse("vmux://open?url=https%3A%2F%2Fvmux.ai%2Fdocs"),
            Ok(DeepLinkIntent::OpenUrl {
                url: "https://vmux.ai/docs".to_string()
            })
        );
        assert_eq!(
            DeepLinkIntent::parse("vmux://open?url=file%3A%2F%2F%2Fetc%2Fpasswd"),
            Err(DeepLinkError::InvalidTargetUrl)
        );
        assert_eq!(
            DeepLinkIntent::parse("vmux://open?url=javascript%3Aalert(1)"),
            Err(DeepLinkError::InvalidTargetUrl)
        );
    }

    #[test]
    fn rejects_invalid_scheme_missing_prompt_oversized_and_control_chars() {
        assert_eq!(
            DeepLinkIntent::parse("https://vmux.ai/run?prompt=hi"),
            Err(DeepLinkError::InvalidScheme)
        );
        assert_eq!(
            DeepLinkIntent::parse("vmux://run?prompt=%20%20"),
            Err(DeepLinkError::MissingPrompt)
        );
        let huge = format!(
            "vmux://run?prompt={}",
            "a".repeat(MAX_DEEP_LINK_PROMPT_BYTES + 1)
        );
        assert_eq!(
            DeepLinkIntent::parse(&huge),
            Err(DeepLinkError::PromptTooLong)
        );
        assert_eq!(
            DeepLinkIntent::parse("vmux://run?prompt=hello%00world"),
            Err(DeepLinkError::InvalidControlChar)
        );
        assert_eq!(
            DeepLinkIntent::parse("vmux://exec?cmd=rm"),
            Err(DeepLinkError::UnsupportedRoute)
        );
    }
}
