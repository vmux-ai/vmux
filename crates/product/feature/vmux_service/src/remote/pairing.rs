#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relay {
    url: String,
}

impl Relay {
    pub const DEFAULT_URL: &'static str = "https://relay.vmux.ai";

    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    pub(crate) fn configured_from(from_env: Option<&str>, persisted: Option<&str>) -> Self {
        if let Some(from_env) = from_env
            && let Some(relay) = Self::normalized(from_env)
        {
            return relay;
        }
        if let Some(persisted) = persisted
            && let Some(recorded) = PersistedRelay::parse(persisted)
        {
            return recorded.relay();
        }
        Self::resolve(None)
    }

    pub fn resolve(from_env: Option<&str>) -> Self {
        let asked = from_env.unwrap_or(Self::DEFAULT_URL);
        Self::normalized(asked).unwrap_or_else(|| Self::new(Self::DEFAULT_URL))
    }

    pub fn normalized(url: &str) -> Option<Self> {
        let trimmed = url.trim().trim_end_matches('/');
        (!trimmed.is_empty()).then(|| Self::new(trimmed))
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistedRelay {
    relay: Relay,
}

impl From<&Relay> for PersistedRelay {
    fn from(relay: &Relay) -> Self {
        Self {
            relay: Relay::new(relay.url().trim().trim_end_matches('/')),
        }
    }
}

impl PersistedRelay {
    const TRANSPORT: &'static str = "quic";

    pub fn parse(contents: &str) -> Option<Self> {
        let (transport, url) = contents.trim().split_once(char::is_whitespace)?;
        if transport != Self::TRANSPORT {
            return None;
        }
        let relay = Relay::normalized(url)?;
        Some(Self { relay })
    }

    pub fn contents(&self) -> String {
        format!("{} {}", Self::TRANSPORT, self.relay.url())
    }

    pub fn relay(self) -> Relay {
        self.relay
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedPairing {
    pub relay: Relay,
    pub pairing_token: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingInfo {
    pub url: String,
    pub deep_link: String,
}

impl PairingInfo {
    pub fn new(
        base_url: &str,
        relay_token: &str,
        pairing_token: &str,
        fingerprint: &str,
        device: &str,
    ) -> Result<Self, String> {
        let link = vmux_transport::PairingLink {
            base_url: base_url.to_string(),
            relay_token: relay_token.to_string(),
            pairing_token: pairing_token.to_string(),
            fingerprint: fingerprint.to_string(),
            device: device.to_string(),
        };
        Ok(Self {
            url: vmux_transport::PairingWebUrl::try_from(&link)
                .map_err(|error| error.to_string())?
                .0,
            deep_link: vmux_transport::PairingDeepLink::try_from(&link)
                .map_err(|error| error.to_string())?
                .0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_reaches_both_pairing_shapes() {
        let pairing = PairingInfo::new(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "abc123",
            "dev-1",
        )
        .unwrap();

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
        let pairing = PairingInfo::new(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "",
            "dev-1",
        )
        .unwrap();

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
        let pairing = PairingInfo::new(
            "https://relay.vmux.ai",
            "relay-secret",
            "pairing-secret",
            "abc123",
            "dev-2",
        )
        .unwrap();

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
                Relay::resolve(from_env).url(),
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
                PersistedRelay::parse(contents),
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
            let parsed = PersistedRelay::parse(contents).expect("tagged file should parse");
            assert_eq!(parsed.relay().url(), expected, "contents = {contents:?}");
        }
    }

    #[test]
    fn what_this_build_writes_reads_back_as_the_same_relay() {
        let relay = Relay::new("  https://relay.example.com:9443/  ");
        let contents = PersistedRelay::from(&relay).contents();

        assert_eq!(
            PersistedRelay::parse(&contents).map(PersistedRelay::relay),
            Some(Relay::new("https://relay.example.com:9443"))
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
                Relay::configured_from(from_env, persisted).url(),
                expected,
                "from_env = {from_env:?}, persisted = {persisted:?}"
            );
        }
    }
}
