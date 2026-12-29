use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::str::FromStr;

use url::{Url, form_urlencoded};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PairingLinkError {
    MissingUrl,
    InvalidUrl,
    MissingAddress,
    InvalidAddress,
    UnsupportedScheme,
    MissingToken,
}

impl fmt::Display for PairingLinkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingUrl => {
                formatter.write_str("pairing link must contain an http or https URL")
            }
            Self::InvalidUrl => formatter.write_str("pairing link is not a valid URL"),
            Self::MissingAddress => formatter.write_str("pairing link is missing a host address"),
            Self::InvalidAddress => formatter.write_str("pairing link host address is invalid"),
            Self::UnsupportedScheme => {
                formatter.write_str("pairing link host address must use http or https")
            }
            Self::MissingToken => formatter.write_str("pairing link is missing a pairing token"),
        }
    }
}

impl Error for PairingLinkError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingLink {
    pub base_url: String,
    pub relay_token: String,
    pub pairing_token: String,
    pub fingerprint: String,
    pub device: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingWebUrl(pub String);

impl TryFrom<&PairingLink> for PairingWebUrl {
    type Error = PairingLinkError;

    fn try_from(link: &PairingLink) -> Result<Self, Self::Error> {
        let mut url = Url::parse(&link.base_url).map_err(|_| PairingLinkError::InvalidAddress)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(PairingLinkError::UnsupportedScheme);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(PairingLinkError::InvalidAddress);
        }
        url.set_fragment(None);
        url.set_query(None);
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        if !link.relay_token.is_empty() {
            serializer.append_pair("relay_token", &link.relay_token);
        }
        serializer.append_pair("pairing_token", &link.pairing_token);
        if !link.fingerprint.is_empty() {
            serializer.append_pair("fp", &link.fingerprint);
        }
        serializer.append_pair("device", &link.device);
        let fragment = serializer.finish();
        url.set_fragment(Some(&fragment));
        Ok(Self(url.to_string()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingDeepLink(pub String);

impl TryFrom<(&PairingLink, &str)> for PairingDeepLink {
    type Error = PairingLinkError;

    fn try_from((link, scheme): (&PairingLink, &str)) -> Result<Self, Self::Error> {
        let scheme = scheme.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid_scheme = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !matches!(
                scheme.as_str(),
                "http"
                    | "https"
                    | "ws"
                    | "wss"
                    | "ftp"
                    | "file"
                    | "data"
                    | "mailto"
                    | "about"
                    | "blob"
                    | "javascript"
            );
        if !valid_scheme {
            return Err(PairingLinkError::UnsupportedScheme);
        }
        let mut base = Url::parse(&link.base_url).map_err(|_| PairingLinkError::InvalidAddress)?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(PairingLinkError::UnsupportedScheme);
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err(PairingLinkError::InvalidAddress);
        }
        base.set_fragment(None);
        base.set_query(None);
        if base.origin().ascii_serialization() == "null" {
            return Err(PairingLinkError::MissingAddress);
        }
        let normalized_base = base.to_string().trim_end_matches('/').to_string();
        if normalized_base.is_empty() {
            return Err(PairingLinkError::MissingAddress);
        }
        let mut deep_link =
            Url::parse(&format!("{scheme}://pair")).map_err(|_| PairingLinkError::InvalidUrl)?;
        {
            let mut pairs = deep_link.query_pairs_mut();
            pairs.append_pair("base", &normalized_base);
            if !link.relay_token.is_empty() {
                pairs.append_pair("relay_token", &link.relay_token);
            }
            pairs.append_pair("pairing_token", &link.pairing_token);
            if !link.fingerprint.is_empty() {
                pairs.append_pair("fp", &link.fingerprint);
            }
            pairs.append_pair("device", &link.device);
        }
        Ok(Self(deep_link.to_string()))
    }
}

impl PairingLink {
    pub fn parse(input: &str) -> Result<Self, PairingLinkError> {
        input.parse()
    }
}

impl FromStr for PairingLink {
    type Err = PairingLinkError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let input = input.trim();
        let mut start = None;
        let mut search_from = 0;
        while let Some(offset) = input.get(search_from..).and_then(|rest| rest.find("://")) {
            let sep = search_from + offset;
            let prefix = input.get(..sep).unwrap_or_default();
            let scheme_start = prefix
                .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')))
                .map_or(0, |idx| idx + 1);
            let scheme = input.get(scheme_start..sep).unwrap_or_default();
            if scheme
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphabetic())
            {
                start = Some(scheme_start);
                break;
            }
            search_from = sep + 3;
        }
        let start = start.ok_or(PairingLinkError::MissingUrl)?;
        let candidate = input
            .get(start..)
            .unwrap_or_default()
            .split_whitespace()
            .next()
            .unwrap_or_default();
        let parsed = Url::parse(candidate).map_err(|_| PairingLinkError::InvalidUrl)?;
        let (mut base, params) = if matches!(parsed.scheme(), "http" | "https") {
            let mut params = HashMap::new();
            if let Some(fragment) = parsed.fragment() {
                for (name, value) in form_urlencoded::parse(fragment.as_bytes()) {
                    params
                        .entry(name.into_owned())
                        .or_insert_with(|| value.into_owned());
                }
            }
            (parsed, params)
        } else {
            if matches!(
                parsed.scheme(),
                "ws" | "wss" | "ftp" | "file" | "data" | "mailto" | "about" | "blob" | "javascript"
            ) || !parsed
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("pair"))
            {
                return Err(PairingLinkError::InvalidUrl);
            }
            let params: HashMap<String, String> = parsed
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();
            let raw = params.get("base").ok_or(PairingLinkError::MissingAddress)?;
            let base = Url::parse(raw).map_err(|_| PairingLinkError::InvalidAddress)?;
            (base, params)
        };
        if !matches!(base.scheme(), "http" | "https") {
            return Err(PairingLinkError::UnsupportedScheme);
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err(PairingLinkError::InvalidAddress);
        }
        base.set_fragment(None);
        base.set_query(None);
        if base.origin().ascii_serialization() == "null" {
            return Err(PairingLinkError::MissingAddress);
        }
        let base_url = base.to_string().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(PairingLinkError::MissingAddress);
        }
        let required = |key: &str| match params.get(key).or_else(|| params.get("token")) {
            Some(value) if !value.is_empty() => Ok(value.clone()),
            _ => Err(PairingLinkError::MissingToken),
        };
        let relay_token = params
            .get("relay_token")
            .or_else(|| params.get("token"))
            .cloned()
            .unwrap_or_default();
        Ok(Self {
            base_url,
            relay_token,
            pairing_token: required("pairing_token")?,
            fingerprint: params.get("fp").cloned().unwrap_or_default(),
            device: params.get("device").cloned().unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_url_and_deep_link_round_trip_with_special_characters_and_fingerprints() {
        let cases = [
            PairingLink {
                base_url: "https://relay.vmux.ai".into(),
                relay_token: "relay+tok/en=1&foo=bar#baz%20".into(),
                pairing_token: "pair=tok&en?x y".into(),
                fingerprint: "c620a502885ddf230420184cc3a1b190792c14c1049ab76a6a63596054a1025e"
                    .into(),
                device: "MacBook Pro & Co / #1".into(),
            },
            PairingLink {
                base_url: "https://relay.example.com:8443/r/device-1".into(),
                relay_token: "relay-secret".into(),
                pairing_token: "pairing-secret".into(),
                fingerprint: String::new(),
                device: "dev-1".into(),
            },
            PairingLink {
                base_url: "http://127.0.0.1:8787".into(),
                relay_token: "a=b&c=d".into(),
                pairing_token: "e%2Ff+g".into(),
                fingerprint: "fp:01+23/45=".into(),
                device: String::new(),
            },
            PairingLink {
                base_url: "https://relay.vmux.ai".into(),
                relay_token: String::new(),
                pairing_token: "pair-only-token".into(),
                fingerprint: "deadbeef".into(),
                device: "dev-2".into(),
            },
        ];

        for link in cases {
            let web = PairingWebUrl::try_from(&link).unwrap().0;
            for scheme in ["app", "vmux"] {
                let deep = PairingDeepLink::try_from((&link, scheme)).unwrap().0;
                assert!(deep.starts_with(&format!("{scheme}://pair?")), "{deep}");
                if link.fingerprint.is_empty() {
                    assert!(!deep.contains("fp="), "unexpected empty fp in {deep}");
                } else {
                    assert!(deep.contains("fp="), "missing fp in {deep}");
                }
                assert_eq!(PairingLink::parse(&deep), Ok(link.clone()));
            }
            if link.fingerprint.is_empty() {
                assert!(!web.contains("fp="), "unexpected empty fp in {web}");
            } else {
                assert!(web.contains("fp="), "missing fp in {web}");
            }
            assert_eq!(PairingLink::parse(&web), Ok(link));
        }
    }

    #[test]
    fn parse_supports_legacy_single_token_and_surrounding_prose() {
        let parsed =
            PairingLink::parse("paste into Vmux: https://mac.example.ts.net/#token=secret")
                .unwrap();
        assert_eq!(parsed.base_url, "https://mac.example.ts.net");
        assert_eq!(parsed.relay_token, "secret");
        assert_eq!(parsed.pairing_token, "secret");
        assert!(parsed.fingerprint.is_empty());
        assert!(parsed.device.is_empty());
    }

    #[test]
    fn parse_reports_typed_errors() {
        assert_eq!(
            PairingLink::parse("not a link"),
            Err(PairingLinkError::MissingUrl)
        );
        assert_eq!(
            PairingLink::parse("vmux://other?base=https%3A%2F%2Fexample.com&token=t"),
            Err(PairingLinkError::InvalidUrl)
        );
        assert_eq!(
            PairingLink::parse("vmux://pair?token=t"),
            Err(PairingLinkError::MissingAddress)
        );
        assert_eq!(
            PairingLink::parse("vmux://pair?base=not-a-url&token=t"),
            Err(PairingLinkError::InvalidAddress)
        );
        assert_eq!(
            PairingLink::parse("vmux://pair?base=ftp%3A%2F%2Fexample.com&token=t"),
            Err(PairingLinkError::UnsupportedScheme)
        );
        assert_eq!(
            PairingLink::parse("https://relay.vmux.ai/#device=dev-1"),
            Err(PairingLinkError::MissingToken)
        );
        assert_eq!(
            PairingDeepLink::try_from((
                &PairingLink {
                    base_url: "https://relay.example.com".into(),
                    relay_token: String::new(),
                    pairing_token: "t".into(),
                    fingerprint: String::new(),
                    device: String::new(),
                },
                "https",
            )),
            Err(PairingLinkError::UnsupportedScheme)
        );
    }
}
