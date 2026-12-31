use std::fmt;

pub use vmux_transport::service_contract::PairingInfo;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relay {
    url: String,
}

impl Relay {
    pub const DEFAULT_URL: &'static str = "https://relay.vmux.ai";
}

impl AsRef<str> for Relay {
    fn as_ref(&self) -> &str {
        &self.url
    }
}

impl From<String> for Relay {
    fn from(url: String) -> Self {
        Self { url }
    }
}

impl TryFrom<&str> for Relay {
    type Error = ();

    fn try_from(url: &str) -> Result<Self, ()> {
        let trimmed = url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            Err(())
        } else {
            Ok(Self {
                url: trimmed.to_string(),
            })
        }
    }
}

impl From<Option<&str>> for Relay {
    fn from(from_env: Option<&str>) -> Self {
        let asked = from_env.unwrap_or(Self::DEFAULT_URL);
        Self::try_from(asked).unwrap_or_else(|()| Self {
            url: Self::DEFAULT_URL.to_string(),
        })
    }
}

impl From<(Option<&str>, Option<&str>, &str)> for Relay {
    fn from((from_env, persisted, default_url): (Option<&str>, Option<&str>, &str)) -> Self {
        if let Some(from_env) = from_env
            && let Ok(relay) = Self::try_from(from_env)
        {
            return relay;
        }
        if let Some(persisted) = persisted
            && let Ok(recorded) = PersistedRelay::try_from(persisted)
        {
            return Self::from(recorded);
        }
        Self::try_from(default_url).unwrap_or_else(|()| Self {
            url: Self::DEFAULT_URL.to_string(),
        })
    }
}

impl From<(Option<&str>, Option<&str>)> for Relay {
    fn from((from_env, persisted): (Option<&str>, Option<&str>)) -> Self {
        Self::from((from_env, persisted, Self::DEFAULT_URL))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistedRelay {
    relay: Relay,
}

impl From<&Relay> for PersistedRelay {
    fn from(relay: &Relay) -> Self {
        Self {
            relay: Relay::from(relay.as_ref().trim().trim_end_matches('/').to_string()),
        }
    }
}

impl From<PersistedRelay> for Relay {
    fn from(persisted: PersistedRelay) -> Self {
        persisted.relay
    }
}

impl PersistedRelay {
    const TRANSPORT: &'static str = "quic";
}

impl TryFrom<&str> for PersistedRelay {
    type Error = ();

    fn try_from(contents: &str) -> Result<Self, ()> {
        let (transport, url) = contents.trim().split_once(char::is_whitespace).ok_or(())?;
        if transport != Self::TRANSPORT {
            return Err(());
        }
        let relay = Relay::try_from(url)?;
        Ok(Self { relay })
    }
}

impl fmt::Display for PersistedRelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", Self::TRANSPORT, self.relay.as_ref())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedPairing {
    pub relay: Relay,
    pub pairing_token: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_pairing(
        base_url: &str,
        relay_token: &str,
        pairing_token: &str,
        fingerprint: &str,
        device: &str,
    ) -> PairingInfo {
        PairingInfo::try_from(&vmux_transport::PairingLink {
            base_url: base_url.to_string(),
            relay_token: relay_token.to_string(),
            pairing_token: pairing_token.to_string(),
            fingerprint: fingerprint.to_string(),
            device: device.to_string(),
        })
        .unwrap()
    }

    #[test]
    fn a_fingerprint_reaches_both_pairing_shapes() {
        let pairing = build_pairing(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "abc123",
            "dev-1",
        );

        assert_eq!(
            pairing.url,
            "https://relay.vmux.ai/#relay_token=relay-secret&pairing_token=pairing-secret&fp=abc123&device=dev-1"
        );
        assert_eq!(
            pairing.deep_link,
            "vmux://pair?base=https%3A%2F%2Frelay.vmux.ai&relay_token=relay-secret&pairing_token=pairing-secret&fp=abc123&device=dev-1"
        );
    }

    #[test]
    fn an_absent_fingerprint_leaves_both_shapes_well_formed() {
        let pairing = build_pairing(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "",
            "dev-1",
        );

        assert_eq!(
            pairing.url,
            "https://relay.vmux.ai/#relay_token=relay-secret&pairing_token=pairing-secret&device=dev-1"
        );
        assert_eq!(
            pairing.deep_link,
            "vmux://pair?base=https%3A%2F%2Frelay.vmux.ai&relay_token=relay-secret&pairing_token=pairing-secret&device=dev-1"
        );
    }

    #[test]
    fn every_pairing_shape_names_a_device() {
        let pairing = build_pairing(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "abc123",
            "dev-2",
        );

        assert!(pairing.url.contains("device=dev-2"));
        assert!(pairing.deep_link.contains("device=dev-2"));
    }

    #[test]
    fn a_blank_relay_setting_falls_back_to_the_hosted_one() {
        for (from_env, expected) in [
            (None, Relay::DEFAULT_URL),
            (Some(""), Relay::DEFAULT_URL),
            (Some("   "), Relay::DEFAULT_URL),
            (
                Some("https://relay.example.com/"),
                "https://relay.example.com",
            ),
            (Some("  https://localhost:8788  "), "https://localhost:8788"),
        ] {
            assert_eq!(
                Relay::from(from_env).as_ref(),
                expected,
                "from_env = {from_env:?}"
            );
        }
    }

    #[test]
    fn an_untagged_relay_file_is_not_a_dial_target() {
        for contents in [
            "https://localhost:8788",
            "https://relay.vmux.ai",
            "   https://localhost:8788   ",
            "",
            "   ",
            "http2 https://localhost:8788",
        ] {
            assert_eq!(
                PersistedRelay::try_from(contents).ok(),
                None,
                "contents = {contents:?}"
            );
        }
    }

    #[test]
    fn a_tagged_relay_file_is_honoured_whatever_port_it_names() {
        for (contents, expected) in [
            ("quic https://localhost:8788", "https://localhost:8788"),
            ("quic https://localhost:8787", "https://localhost:8787"),
            (
                "quic https://relay.example.com:9443/",
                "https://relay.example.com:9443",
            ),
            ("  quic   https://relay.vmux.ai  ", "https://relay.vmux.ai"),
        ] {
            let parsed = PersistedRelay::try_from(contents).expect("tagged file should parse");
            assert_eq!(
                Relay::from(parsed).as_ref(),
                expected,
                "contents = {contents:?}"
            );
        }
    }

    #[test]
    fn what_this_build_writes_reads_back_as_the_same_relay() {
        let relay = Relay::from("  https://relay.example.com:9443/  ".to_string());
        let contents = PersistedRelay::from(&relay).to_string();

        assert_eq!(
            PersistedRelay::try_from(contents.as_str())
                .ok()
                .map(Relay::from),
            Some(Relay::from("https://relay.example.com:9443".to_string()))
        );
    }

    #[test]
    fn the_dial_target_prefers_the_environment_then_a_tagged_file() {
        for (from_env, persisted, expected) in [
            (None, None, Relay::DEFAULT_URL),
            (None, Some("https://localhost:8788"), Relay::DEFAULT_URL),
            (
                None,
                Some("quic https://localhost:8788"),
                "https://localhost:8788",
            ),
            (
                Some("https://localhost:8787"),
                Some("quic https://localhost:9999"),
                "https://localhost:8787",
            ),
            (
                Some("   "),
                Some("quic https://localhost:9999"),
                "https://localhost:9999",
            ),
            (
                Some("   "),
                Some("https://localhost:8788"),
                Relay::DEFAULT_URL,
            ),
        ] {
            assert_eq!(
                Relay::from((from_env, persisted)).as_ref(),
                expected,
                "from_env = {from_env:?}, persisted = {persisted:?}"
            );
        }
    }
}
