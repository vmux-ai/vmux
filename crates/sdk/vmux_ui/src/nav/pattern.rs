use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::str::from_utf8;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RouteSegment {
    Static(String),
    Param(String),
    Wildcard(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RoutePattern {
    pub segments: Vec<RouteSegment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RouteMatchInput<'a> {
    pub pattern: &'a str,
    pub url: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteMatch {
    pub path: String,
    pub params: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteMatchError {
    EmptyPattern,
    InvalidSegment(String),
    WildcardNotTrailing(String),
    InvalidPercentEncoding(String),
    SegmentMismatch { expected: String, actual: String },
    LengthMismatch { expected: usize, actual: usize },
}

impl fmt::Display for RouteMatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPattern => f.write_str("route pattern must not be empty"),
            Self::InvalidSegment(segment) => write!(f, "invalid route segment `{segment}`"),
            Self::WildcardNotTrailing(segment) => {
                write!(f, "wildcard segment `{segment}` must be the final segment")
            }
            Self::InvalidPercentEncoding(value) => {
                write!(f, "invalid percent-encoding in `{value}`")
            }
            Self::SegmentMismatch { expected, actual } => {
                write!(f, "route segment `{actual}` did not match `{expected}`")
            }
            Self::LengthMismatch { expected, actual } => {
                write!(f, "expected {expected} route segments, got {actual}")
            }
        }
    }
}

impl Error for RouteMatchError {}

impl TryFrom<&str> for RoutePattern {
    type Error = RouteMatchError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        if raw.is_empty() {
            return Err(RouteMatchError::EmptyPattern);
        }
        let raw_segments: Vec<&str> = raw.split('/').filter(|part| !part.is_empty()).collect();
        let mut segments = Vec::with_capacity(raw_segments.len());
        let mut names = BTreeSet::new();
        let last_index = raw_segments.len().saturating_sub(1);

        for (index, part) in raw_segments.into_iter().enumerate() {
            if let Some(name) = part.strip_prefix(':') {
                if name.is_empty()
                    || name.contains(':')
                    || name.contains('*')
                    || !names.insert(name.to_string())
                {
                    return Err(RouteMatchError::InvalidSegment(part.to_string()));
                }
                segments.push(RouteSegment::Param(name.to_string()));
            } else if let Some(name) = part.strip_prefix('*') {
                if name.is_empty()
                    || name.contains(':')
                    || name.contains('*')
                    || !names.insert(name.to_string())
                {
                    return Err(RouteMatchError::InvalidSegment(part.to_string()));
                }
                if index != last_index {
                    return Err(RouteMatchError::WildcardNotTrailing(part.to_string()));
                }
                segments.push(RouteSegment::Wildcard(name.to_string()));
            } else {
                segments.push(RouteSegment::Static(part.to_string()));
            }
        }

        Ok(Self { segments })
    }
}

impl TryFrom<RouteMatchInput<'_>> for RouteMatch {
    type Error = RouteMatchError;

    fn try_from(input: RouteMatchInput<'_>) -> Result<Self, Self::Error> {
        let decode = |raw: &str, plus_as_space: bool| -> Result<String, RouteMatchError> {
            let bytes = raw.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut idx = 0;
            while idx < bytes.len() {
                match bytes[idx] {
                    b'+' if plus_as_space => {
                        out.push(b' ');
                        idx += 1;
                    }
                    b'%' => {
                        let byte = bytes
                            .get(idx + 1..idx + 3)
                            .and_then(|slice| from_utf8(slice).ok())
                            .filter(|text| text.bytes().all(|b| b.is_ascii_hexdigit()))
                            .and_then(|text| u8::from_str_radix(text, 16).ok())
                            .ok_or_else(|| {
                                RouteMatchError::InvalidPercentEncoding(raw.to_string())
                            })?;
                        out.push(byte);
                        idx += 3;
                    }
                    byte => {
                        out.push(byte);
                        idx += 1;
                    }
                }
            }
            String::from_utf8(out)
                .map_err(|_| RouteMatchError::InvalidPercentEncoding(raw.to_string()))
        };

        let pattern = RoutePattern::try_from(input.pattern)?;
        let before_hash = input.url.split_once('#').map_or(input.url, |(p, _)| p);
        let (raw_path, raw_query) = before_hash
            .split_once('?')
            .map_or((before_hash, None), |(p, q)| (p, Some(q)));
        let url_segments: Vec<&str> = raw_path.split('/').filter(|p| !p.is_empty()).collect();
        let has_wildcard = matches!(pattern.segments.last(), Some(RouteSegment::Wildcard(_)));
        let expected_len = pattern.segments.len();
        if url_segments.len() < expected_len
            || (!has_wildcard && url_segments.len() != expected_len)
        {
            return Err(RouteMatchError::LengthMismatch {
                expected: expected_len,
                actual: url_segments.len(),
            });
        }

        let mut params = BTreeMap::new();
        for (index, segment) in pattern.segments.iter().enumerate() {
            match segment {
                RouteSegment::Static(expected) => {
                    let actual = decode(url_segments[index], false)?;
                    if actual != *expected {
                        return Err(RouteMatchError::SegmentMismatch {
                            expected: expected.clone(),
                            actual,
                        });
                    }
                }
                RouteSegment::Param(name) => {
                    params.insert(name.clone(), decode(url_segments[index], false)?);
                }
                RouteSegment::Wildcard(name) => {
                    let mut tail = Vec::with_capacity(url_segments.len() - index);
                    for &part in &url_segments[index..] {
                        tail.push(decode(part, false)?);
                    }
                    params.insert(name.clone(), tail.join("/"));
                }
            }
        }

        let mut query = BTreeMap::new();
        for pair in raw_query.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
            let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
            if !raw_key.is_empty() {
                query.insert(decode(raw_key, true)?, decode(raw_value, true)?);
            }
        }

        let path = if url_segments.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", url_segments.join("/"))
        };
        Ok(Self {
            path,
            params,
            query,
        })
    }
}

impl TryFrom<(&str, &str)> for RouteMatch {
    type Error = RouteMatchError;

    fn try_from((pattern, url): (&str, &str)) -> Result<Self, Self::Error> {
        Self::try_from(RouteMatchInput { pattern, url })
    }
}
