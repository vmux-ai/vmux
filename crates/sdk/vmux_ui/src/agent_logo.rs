use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use std::sync::LazyLock;

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/acp-logos/catalog.json"))
        .expect("bundled ACP logo catalog must be valid")
});

#[derive(Deserialize)]
struct Catalog {
    logos: Vec<Logo>,
}

#[derive(Deserialize)]
pub struct Logo {
    id: String,
    aliases: Vec<String>,
    svg: String,
}

impl TryFrom<&str> for &'static Logo {
    type Error = ();

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let path = source
            .strip_prefix("https://cdn.agentclientprotocol.com/registry/")
            .ok_or(())?;
        let filename = path.rsplit('/').next().ok_or(())?;
        let id = filename.strip_suffix(".svg").ok_or(())?;
        CATALOG
            .logos
            .iter()
            .find(|logo| logo.id == id || logo.aliases.iter().any(|alias| alias == id))
            .ok_or(())
    }
}

pub struct MatchedLogo(pub Option<&'static Logo>);

impl From<&str> for MatchedLogo {
    fn from(agent_id: &str) -> Self {
        let id = agent_id.to_ascii_lowercase();
        for logo in &CATALOG.logos {
            if logo.id == id || logo.aliases.iter().any(|alias| alias == &id) {
                return Self(Some(logo));
            }
        }
        for token in id.split(|character: char| !character.is_ascii_alphanumeric()) {
            let canonical = match token {
                "claude" => "claude-acp",
                "codex" => "codex-acp",
                "gemini" => "gemini",
                "mistral" | "vibe" => "mistral-vibe",
                _ => continue,
            };
            for logo in &CATALOG.logos {
                if logo.id == canonical {
                    return Self(Some(logo));
                }
            }
        }
        Self(None)
    }
}

impl From<&Logo> for String {
    fn from(logo: &Logo) -> Self {
        let mut svg = logo.svg.clone();
        if svg.contains("currentColor")
            && let Some(root) = svg.find("<svg")
            && let Some(end) = svg.get(root..).and_then(|rest| rest.find('>'))
        {
            svg.insert_str(root + end + 1, "<style>svg{color:#52525b}@media(prefers-color-scheme:dark){svg{color:#d4d4d8}}</style>");
        }
        format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_brand_assets_are_offline_and_keep_their_upstream_colors() {
        for (id, color) in [
            ("claude", "#D97757"),
            ("codex-acp", "#3941FF"),
            ("gemini-cli", "#3186FF"),
            ("mistral-vibe", "#FA500F"),
        ] {
            let source = String::from(MatchedLogo::from(id).0.unwrap());
            let data = source.strip_prefix("data:image/svg+xml;base64,").unwrap();
            let svg = String::from_utf8(STANDARD.decode(data).unwrap()).unwrap();
            assert!(
                svg.contains(color),
                "upstream brand color is missing for {id}"
            );
            assert!(svg.contains("<svg"));
        }
    }

    #[test]
    fn catalog_is_complete_unique_and_keeps_unmatched_agent_shapes() {
        let expected = [
            "agoragentic-acp",
            "amp-acp",
            "antigravity-acp",
            "auggie",
            "autohand",
            "bob",
            "claude-acp",
            "cline",
            "codebuddy-code",
            "codex-acp",
            "cortex-code",
            "corust-agent",
            "crow-cli",
            "cursor",
            "deepagents",
            "devin",
            "dimcode",
            "dirac",
            "factory-droid",
            "fast-agent",
            "gemini",
            "github-copilot-cli",
            "glm-acp-agent",
            "goose",
            "grok-build",
            "harn",
            "junie",
            "kilo",
            "kimchi",
            "kimi",
            "kimi-code",
            "kiro",
            "minimax-code",
            "minion-code",
            "mistral-vibe",
            "nova",
            "opencode",
            "opencode-v2",
            "pi-acp",
            "poolside",
            "qoder",
            "qwen-code",
            "sigit",
            "stakpak",
            "vtcode",
        ];
        let actual: Vec<_> = CATALOG.logos.iter().map(|logo| logo.id.as_str()).collect();
        assert_eq!(actual, expected);
        for id in ["bob", "nova", "pi-acp"] {
            let logo = MatchedLogo::from(id).0.unwrap();
            assert!(logo.svg.contains("currentColor"));
            let encoded = String::from(logo);
            let svg = STANDARD.decode(encoded.split(',').nth(1).unwrap()).unwrap();
            assert!(
                String::from_utf8(svg)
                    .unwrap()
                    .contains("prefers-color-scheme:dark")
            );
        }
        assert!(MatchedLogo::from("unknown-provider").0.is_none());
    }
}
