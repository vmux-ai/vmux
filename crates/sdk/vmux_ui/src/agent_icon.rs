use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use base64::Engine;
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

use crate::cn::cn;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum AgentIconVariant {
    #[default]
    Color,
    Mono,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
#[vmux_api::variant_names]
pub enum AgentIcon {
    Amp,
    Antigravity,
    Anthropic,
    Claude,
    Cline,
    CodeBuddy,
    Codex,
    Cursor,
    DeepSeek,
    Devin,
    Gemini,
    GitHubCopilot,
    Glm,
    Google,
    Goose,
    Grok,
    HuggingFace,
    Junie,
    KiloCode,
    Kimi,
    Kiro,
    Lovable,
    MetaAi,
    Minimax,
    Mistral,
    Nova,
    Ollama,
    OpenAi,
    OpenCode,
    Perplexity,
    Poolside,
    Qoder,
    Qwen,
    Replit,
    RooCode,
    Snowflake,
    Trae,
    V0,
    Windsurf,
}

impl FromStr for AgentIcon {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "Amp" => Ok(Self::Amp),
            "Antigravity" => Ok(Self::Antigravity),
            "Anthropic" => Ok(Self::Anthropic),
            "Claude" => Ok(Self::Claude),
            "Cline" => Ok(Self::Cline),
            "CodeBuddy" => Ok(Self::CodeBuddy),
            "Codex" => Ok(Self::Codex),
            "Cursor" => Ok(Self::Cursor),
            "DeepSeek" => Ok(Self::DeepSeek),
            "Devin" => Ok(Self::Devin),
            "Gemini" => Ok(Self::Gemini),
            "GitHubCopilot" => Ok(Self::GitHubCopilot),
            "Glm" => Ok(Self::Glm),
            "Google" => Ok(Self::Google),
            "Goose" => Ok(Self::Goose),
            "Grok" => Ok(Self::Grok),
            "HuggingFace" => Ok(Self::HuggingFace),
            "Junie" => Ok(Self::Junie),
            "KiloCode" => Ok(Self::KiloCode),
            "Kimi" => Ok(Self::Kimi),
            "Kiro" => Ok(Self::Kiro),
            "Lovable" => Ok(Self::Lovable),
            "MetaAi" => Ok(Self::MetaAi),
            "Minimax" => Ok(Self::Minimax),
            "Mistral" => Ok(Self::Mistral),
            "Nova" => Ok(Self::Nova),
            "Ollama" => Ok(Self::Ollama),
            "OpenAi" => Ok(Self::OpenAi),
            "OpenCode" => Ok(Self::OpenCode),
            "Perplexity" => Ok(Self::Perplexity),
            "Poolside" => Ok(Self::Poolside),
            "Qoder" => Ok(Self::Qoder),
            "Qwen" => Ok(Self::Qwen),
            "Replit" => Ok(Self::Replit),
            "RooCode" => Ok(Self::RooCode),
            "Snowflake" => Ok(Self::Snowflake),
            "Trae" => Ok(Self::Trae),
            "V0" => Ok(Self::V0),
            "Windsurf" => Ok(Self::Windsurf),
            _ => Err(()),
        }
    }
}

impl TryFrom<&str> for AgentIcon {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let lower = value.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Err(());
        }
        if let Some(exact) = match lower.as_str() {
            "claude-acp" | "claude-code" | "claudecode" => Some(Self::Claude),
            "codex-acp" => Some(Self::Codex),
            "gemini-cli" | "geminicli" => Some(Self::Gemini),
            "mistral-vibe" => Some(Self::Mistral),
            "github-copilot-cli" | "github-copilot" | "githubcopilot" => Some(Self::GitHubCopilot),
            "glm-acp-agent" | "chatglm" | "glmv" => Some(Self::Glm),
            "cortex-code" => Some(Self::Snowflake),
            "opencode-v2" => Some(Self::OpenCode),
            "kimi-code" => Some(Self::Kimi),
            "minimax-code" => Some(Self::Minimax),
            "qwen-code" => Some(Self::Qwen),
            "codebuddy-code" => Some(Self::CodeBuddy),
            "grok-build" => Some(Self::Grok),
            "amp-acp" => Some(Self::Amp),
            "antigravity-acp" => Some(Self::Antigravity),
            _ => None,
        } {
            return Ok(exact);
        }
        for token in lower.split(|character: char| !character.is_ascii_alphanumeric()) {
            let matched = match token {
                "amp" => Some(Self::Amp),
                "antigravity" => Some(Self::Antigravity),
                "anthropic" => Some(Self::Anthropic),
                "claude" | "claudecode" => Some(Self::Claude),
                "cline" => Some(Self::Cline),
                "codebuddy" => Some(Self::CodeBuddy),
                "codex" => Some(Self::Codex),
                "cursor" => Some(Self::Cursor),
                "deepseek" => Some(Self::DeepSeek),
                "devin" => Some(Self::Devin),
                "gemini" | "geminicli" => Some(Self::Gemini),
                "copilot" | "githubcopilot" => Some(Self::GitHubCopilot),
                "glm" | "glmv" | "chatglm" | "zhipu" => Some(Self::Glm),
                "google" => Some(Self::Google),
                "goose" => Some(Self::Goose),
                "grok" | "xai" => Some(Self::Grok),
                "huggingface" => Some(Self::HuggingFace),
                "junie" => Some(Self::Junie),
                "kilo" | "kilocode" => Some(Self::KiloCode),
                "kimi" | "moonshot" => Some(Self::Kimi),
                "kiro" => Some(Self::Kiro),
                "lovable" => Some(Self::Lovable),
                "meta" | "metaai" | "llama" => Some(Self::MetaAi),
                "minimax" => Some(Self::Minimax),
                "mistral" | "vibe" => Some(Self::Mistral),
                "nova" => Some(Self::Nova),
                "ollama" => Some(Self::Ollama),
                "openai" => Some(Self::OpenAi),
                "opencode" => Some(Self::OpenCode),
                "perplexity" => Some(Self::Perplexity),
                "poolside" => Some(Self::Poolside),
                "qoder" => Some(Self::Qoder),
                "qwen" => Some(Self::Qwen),
                "replit" => Some(Self::Replit),
                "roo" | "roocode" => Some(Self::RooCode),
                "snowflake" | "cortex" => Some(Self::Snowflake),
                "trae" => Some(Self::Trae),
                "v0" => Some(Self::V0),
                "windsurf" | "codeium" => Some(Self::Windsurf),
                _ => None,
            };
            if let Some(icon) = matched {
                return Ok(icon);
            }
        }
        Err(())
    }
}

impl fmt::Display for AgentIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Amp => "Amp",
            Self::Antigravity => "Antigravity",
            Self::Anthropic => "Anthropic",
            Self::Claude => "Claude",
            Self::Cline => "Cline",
            Self::CodeBuddy => "CodeBuddy",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::DeepSeek => "DeepSeek",
            Self::Devin => "Devin",
            Self::Gemini => "Gemini",
            Self::GitHubCopilot => "GitHub Copilot",
            Self::Glm => "GLM",
            Self::Google => "Google",
            Self::Goose => "Goose",
            Self::Grok => "Grok",
            Self::HuggingFace => "Hugging Face",
            Self::Junie => "Junie",
            Self::KiloCode => "Kilo Code",
            Self::Kimi => "Kimi",
            Self::Kiro => "Kiro",
            Self::Lovable => "Lovable",
            Self::MetaAi => "Meta AI",
            Self::Minimax => "MiniMax",
            Self::Mistral => "Mistral",
            Self::Nova => "Nova",
            Self::Ollama => "Ollama",
            Self::OpenAi => "OpenAI",
            Self::OpenCode => "OpenCode",
            Self::Perplexity => "Perplexity",
            Self::Poolside => "Poolside",
            Self::Qoder => "Qoder",
            Self::Qwen => "Qwen",
            Self::Replit => "Replit",
            Self::RooCode => "Roo Code",
            Self::Snowflake => "Snowflake",
            Self::Trae => "Trae",
            Self::V0 => "v0",
            Self::Windsurf => "Windsurf",
        })
    }
}

pub struct AgentIconDataUri(pub String);

impl From<(AgentIcon, AgentIconVariant)> for AgentIconDataUri {
    fn from((icon, variant): (AgentIcon, AgentIconVariant)) -> Self {
        let raw = match variant {
            AgentIconVariant::Color => {
                Option::<&'static str>::from(icon).unwrap_or_else(|| <&'static str>::from(icon))
            }
            AgentIconVariant::Mono => <&'static str>::from(icon),
        };
        let standalone = if raw.contains("currentColor") {
            Cow::Owned(raw.replace("currentColor", "#8b949e"))
        } else {
            Cow::Borrowed(raw)
        };
        Self(format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(standalone.as_bytes())
        ))
    }
}

impl From<AgentIcon> for &'static str {
    fn from(value: AgentIcon) -> Self {
        match value {
            AgentIcon::Amp => include_str!("../assets/agent-icons/amp.svg"),
            AgentIcon::Antigravity => include_str!("../assets/agent-icons/antigravity.svg"),
            AgentIcon::Anthropic => include_str!("../assets/agent-icons/anthropic.svg"),
            AgentIcon::Claude => include_str!("../assets/agent-icons/claude.svg"),
            AgentIcon::Cline => include_str!("../assets/agent-icons/cline.svg"),
            AgentIcon::CodeBuddy => include_str!("../assets/agent-icons/codebuddy.svg"),
            AgentIcon::Codex => include_str!("../assets/agent-icons/codex.svg"),
            AgentIcon::Cursor => include_str!("../assets/agent-icons/cursor.svg"),
            AgentIcon::DeepSeek => include_str!("../assets/agent-icons/deepseek.svg"),
            AgentIcon::Devin => include_str!("../assets/agent-icons/devin.svg"),
            AgentIcon::Gemini => include_str!("../assets/agent-icons/gemini.svg"),
            AgentIcon::GitHubCopilot => include_str!("../assets/agent-icons/githubcopilot.svg"),
            AgentIcon::Glm => include_str!("../assets/agent-icons/glmv.svg"),
            AgentIcon::Google => include_str!("../assets/agent-icons/google.svg"),
            AgentIcon::Goose => include_str!("../assets/agent-icons/goose.svg"),
            AgentIcon::Grok => include_str!("../assets/agent-icons/grok.svg"),
            AgentIcon::HuggingFace => include_str!("../assets/agent-icons/huggingface.svg"),
            AgentIcon::Junie => include_str!("../assets/agent-icons/junie.svg"),
            AgentIcon::KiloCode => include_str!("../assets/agent-icons/kilocode.svg"),
            AgentIcon::Kimi => include_str!("../assets/agent-icons/kimi.svg"),
            AgentIcon::Kiro => include_str!("../assets/agent-icons/kiro.svg"),
            AgentIcon::Lovable => include_str!("../assets/agent-icons/lovable.svg"),
            AgentIcon::MetaAi => include_str!("../assets/agent-icons/metaai.svg"),
            AgentIcon::Minimax => include_str!("../assets/agent-icons/minimax.svg"),
            AgentIcon::Mistral => include_str!("../assets/agent-icons/mistral.svg"),
            AgentIcon::Nova => include_str!("../assets/agent-icons/nova.svg"),
            AgentIcon::Ollama => include_str!("../assets/agent-icons/ollama.svg"),
            AgentIcon::OpenAi => include_str!("../assets/agent-icons/openai.svg"),
            AgentIcon::OpenCode => include_str!("../assets/agent-icons/opencode.svg"),
            AgentIcon::Perplexity => include_str!("../assets/agent-icons/perplexity.svg"),
            AgentIcon::Poolside => include_str!("../assets/agent-icons/poolside.svg"),
            AgentIcon::Qoder => include_str!("../assets/agent-icons/qoder.svg"),
            AgentIcon::Qwen => include_str!("../assets/agent-icons/qwen.svg"),
            AgentIcon::Replit => include_str!("../assets/agent-icons/replit.svg"),
            AgentIcon::RooCode => include_str!("../assets/agent-icons/roocode.svg"),
            AgentIcon::Snowflake => include_str!("../assets/agent-icons/snowflake.svg"),
            AgentIcon::Trae => include_str!("../assets/agent-icons/trae.svg"),
            AgentIcon::V0 => include_str!("../assets/agent-icons/v0.svg"),
            AgentIcon::Windsurf => include_str!("../assets/agent-icons/windsurf.svg"),
        }
    }
}

impl From<AgentIcon> for Option<&'static str> {
    fn from(value: AgentIcon) -> Self {
        match value {
            AgentIcon::Amp => Some(include_str!("../assets/agent-icons/amp-color.svg")),
            AgentIcon::Antigravity => {
                Some(include_str!("../assets/agent-icons/antigravity-color.svg"))
            }
            AgentIcon::Claude => Some(include_str!("../assets/agent-icons/claude-color.svg")),
            AgentIcon::CodeBuddy => Some(include_str!("../assets/agent-icons/codebuddy-color.svg")),
            AgentIcon::Codex => Some(include_str!("../assets/agent-icons/codex-color.svg")),
            AgentIcon::DeepSeek => Some(include_str!("../assets/agent-icons/deepseek-color.svg")),
            AgentIcon::Devin => Some(include_str!("../assets/agent-icons/devin-color.svg")),
            AgentIcon::Gemini => Some(include_str!("../assets/agent-icons/gemini-color.svg")),
            AgentIcon::Glm => Some(include_str!("../assets/agent-icons/glmv-color.svg")),
            AgentIcon::Google => Some(include_str!("../assets/agent-icons/google-color.svg")),
            AgentIcon::HuggingFace => {
                Some(include_str!("../assets/agent-icons/huggingface-color.svg"))
            }
            AgentIcon::Junie => Some(include_str!("../assets/agent-icons/junie-color.svg")),
            AgentIcon::Kimi => Some(include_str!("../assets/agent-icons/kimi-color.svg")),
            AgentIcon::Kiro => Some(include_str!("../assets/agent-icons/kiro-color.svg")),
            AgentIcon::Lovable => Some(include_str!("../assets/agent-icons/lovable-color.svg")),
            AgentIcon::MetaAi => Some(include_str!("../assets/agent-icons/metaai-color.svg")),
            AgentIcon::Minimax => Some(include_str!("../assets/agent-icons/minimax-color.svg")),
            AgentIcon::Mistral => Some(include_str!("../assets/agent-icons/mistral-color.svg")),
            AgentIcon::Nova => Some(include_str!("../assets/agent-icons/nova-color.svg")),
            AgentIcon::Perplexity => {
                Some(include_str!("../assets/agent-icons/perplexity-color.svg"))
            }
            AgentIcon::Poolside => Some(include_str!("../assets/agent-icons/poolside-color.svg")),
            AgentIcon::Qoder => Some(include_str!("../assets/agent-icons/qoder-color.svg")),
            AgentIcon::Qwen => Some(include_str!("../assets/agent-icons/qwen-color.svg")),
            AgentIcon::Replit => Some(include_str!("../assets/agent-icons/replit-color.svg")),
            AgentIcon::Snowflake => Some(include_str!("../assets/agent-icons/snowflake-color.svg")),
            AgentIcon::Trae => Some(include_str!("../assets/agent-icons/trae-color.svg")),
            _ => None,
        }
    }
}

#[component]
pub fn ProviderIconView(
    icon: AgentIcon,
    #[props(default)] variant: AgentIconVariant,
    #[props(default)] class: String,
) -> Element {
    let scope = use_hook(|| current_scope_id().0);
    let raw = match variant {
        AgentIconVariant::Color => {
            Option::<&'static str>::from(icon).unwrap_or_else(|| <&'static str>::from(icon))
        }
        AgentIconVariant::Mono => <&'static str>::from(icon),
    };
    let markup = if !raw.contains("url(#") {
        Cow::Borrowed(raw)
    } else {
        let prefix = format!("ai-{scope}-");
        Cow::Owned(
            raw.replace("id=\"", &format!("id=\"{prefix}"))
                .replace("url(#", &format!("url(#{prefix}")),
        )
    };
    let class = cn([
        "inline-flex shrink-0 items-center justify-center [&>svg]:size-full",
        class.as_str(),
    ]);
    rsx! {
        span {
            class,
            role: "img",
            aria_label: icon.to_string(),
            dangerous_inner_html: "{markup}",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_declared_agent_icon_parses_and_provides_valid_svg() {
        for &name in AgentIcon::VARIANT_NAMES {
            let icon = name.parse::<AgentIcon>().expect(name);
            let mono = <&str>::from(icon);
            assert!(mono.contains("<svg"), "{name} mono");
            assert!(mono.contains("viewBox="), "{name} mono viewBox");
            assert!(mono.contains("currentColor"), "{name} mono currentColor");
            if let Some(color) = Option::<&str>::from(icon) {
                assert!(color.contains("<svg"), "{name} color");
                assert!(color.contains("viewBox="), "{name} color viewBox");
            }
            assert!(
                AgentIconDataUri::from((icon, AgentIconVariant::Color))
                    .0
                    .starts_with("data:image/svg+xml;base64,"),
                "{name} data uri"
            );
        }
    }

    #[test]
    fn resolves_acp_registry_ids_and_rejects_partial_word_matches() {
        for (id, expected) in [
            ("claude-acp", AgentIcon::Claude),
            ("codex-acp", AgentIcon::Codex),
            ("gemini", AgentIcon::Gemini),
            ("mistral-vibe", AgentIcon::Mistral),
            ("amp-acp", AgentIcon::Amp),
            ("antigravity-acp", AgentIcon::Antigravity),
            ("cline", AgentIcon::Cline),
            ("codebuddy-code", AgentIcon::CodeBuddy),
            ("cortex-code", AgentIcon::Snowflake),
            ("cursor", AgentIcon::Cursor),
            ("devin", AgentIcon::Devin),
            ("github-copilot-cli", AgentIcon::GitHubCopilot),
            ("glm-acp-agent", AgentIcon::Glm),
            ("goose", AgentIcon::Goose),
            ("grok-build", AgentIcon::Grok),
            ("junie", AgentIcon::Junie),
            ("kilo", AgentIcon::KiloCode),
            ("kimi-code", AgentIcon::Kimi),
            ("kiro", AgentIcon::Kiro),
            ("minimax-code", AgentIcon::Minimax),
            ("nova", AgentIcon::Nova),
            ("opencode", AgentIcon::OpenCode),
            ("opencode-v2", AgentIcon::OpenCode),
            ("poolside", AgentIcon::Poolside),
            ("qoder", AgentIcon::Qoder),
            ("qwen-code", AgentIcon::Qwen),
        ] {
            assert_eq!(AgentIcon::try_from(id).ok(), Some(expected), "{id}");
        }
        assert_eq!(AgentIcon::try_from("claudex").ok(), None);
        assert_eq!(AgentIcon::try_from("unknown-agent").ok(), None);
        assert_eq!(AgentIcon::try_from("").ok(), None);
    }

    #[component]
    fn TwoGeminiIcons() -> Element {
        rsx! {
            div {
                ProviderIconView { icon: AgentIcon::Gemini, variant: AgentIconVariant::Color }
                ProviderIconView { icon: AgentIcon::Gemini, variant: AgentIconVariant::Color }
            }
        }
    }

    #[test]
    fn scoped_svg_isolates_gradient_ids_per_component_instance() {
        let mut dom = VirtualDom::new(TwoGeminiIcons);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        let ids: Vec<&str> = html
            .split("id=\"ai-")
            .skip(1)
            .filter_map(|part| part.split('-').next())
            .collect();
        assert!(ids.len() >= 2, "{html}");
        assert!(
            ids.iter().any(|&id| id != ids[0]),
            "expected distinct scope prefixes across instances: {ids:?}"
        );
        for scope in [ids[0], ids[ids.len() - 1]] {
            assert!(html.contains(&format!("url(#ai-{scope}-")), "{html}");
        }
    }
}
