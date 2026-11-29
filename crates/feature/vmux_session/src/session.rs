use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct AgentConversationTitle(pub String);

impl AgentConversationTitle {
    const MAX_TITLE_CHARS: usize = 72;
    const MAX_SUMMARY_CHARS: usize = 240;

    pub fn from_prompt(text: &str) -> Option<Self> {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return None;
        }
        if normalized.chars().count() <= 120 {
            return Some(Self(normalized));
        }
        let mut title = normalized.chars().take(119).collect::<String>();
        let trimmed_len = title.trim_end().len();
        title.truncate(trimmed_len);
        title.push('…');
        Some(Self(title))
    }

    pub fn summarize_conversation(
        user_prompt: &str,
        assistant_reply: Option<&str>,
    ) -> Option<(String, String)> {
        let cleaned_prompt = Self::first_prose_line(user_prompt)?;
        let title = Self::derive_title(&cleaned_prompt)?;
        let summary_source = assistant_reply
            .and_then(Self::first_prose_line)
            .unwrap_or_else(|| cleaned_prompt.clone());
        let summary = Self::truncate_sentence(&summary_source, Self::MAX_SUMMARY_CHARS)?;
        Some((title, summary))
    }

    fn first_prose_line(text: &str) -> Option<String> {
        let mut in_fence = false;
        for raw_line in text.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence || trimmed.is_empty() {
                continue;
            }
            let stripped = trimmed
                .trim_start_matches(['#', '>', '-', '*', ' '])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !stripped.is_empty() {
                return Some(stripped);
            }
        }
        None
    }

    fn derive_title(line: &str) -> Option<String> {
        let mut text = line.trim();
        let lower = text.to_ascii_lowercase();
        for prefix in [
            "please ",
            "can you please ",
            "could you please ",
            "can you ",
            "could you ",
            "would you ",
            "help me ",
            "i want to ",
            "i need to ",
            "i would like to ",
            "let's ",
        ] {
            if lower.starts_with(prefix) && text.len() > prefix.len() {
                text = text[prefix.len()..].trim();
                break;
            }
        }
        let clause = Self::first_sentence(text)
            .trim_end_matches(['.', '!', '?', ':', ';', ','])
            .trim();
        if clause.is_empty() {
            return None;
        }
        let truncated = Self::truncate_words(clause, Self::MAX_TITLE_CHARS);
        let mut chars = truncated.chars();
        let first = chars.next()?;
        let mut result = String::with_capacity(truncated.len());
        for ch in first.to_uppercase() {
            result.push(ch);
        }
        result.push_str(chars.as_str());
        Some(result)
    }

    fn first_sentence(text: &str) -> &str {
        for (index, ch) in text.char_indices() {
            if matches!(ch, '.' | '!' | '?') {
                let next = index + ch.len_utf8();
                if text.len() == next || text[next..].starts_with(char::is_whitespace) {
                    return &text[..next];
                }
            }
        }
        text
    }

    fn truncate_sentence(text: &str, max_chars: usize) -> Option<String> {
        let sentence = Self::first_sentence(text).trim();
        if sentence.is_empty() {
            return None;
        }
        Some(Self::truncate_words(sentence, max_chars))
    }

    fn truncate_words(text: &str, max_chars: usize) -> String {
        if text.chars().count() <= max_chars {
            return text.to_string();
        }
        let budget = max_chars.saturating_sub(1);
        let mut result = String::new();
        for word in text.split_whitespace() {
            let candidate_len = if result.is_empty() {
                word.chars().count()
            } else {
                result.chars().count() + 1 + word.chars().count()
            };
            if candidate_len > budget {
                break;
            }
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(word);
        }
        if result.is_empty() {
            result = text.chars().take(budget).collect();
        }
        result.push('…');
        result
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranscriptLoading;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct TitlePending;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApprovalCount(pub u32);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ApprovalProjectionSet;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_summary_strips_filler_and_uses_assistant_reply() {
        let (title, summary) = AgentConversationTitle::summarize_conversation(
            "Can you please migrate the ACP tools to CLI? Also update docs.",
            Some("Migrated built-in ACP tools to vmux CLI subcommands. All tests pass."),
        )
        .unwrap();

        assert_eq!(title, "Migrate the ACP tools to CLI");
        assert_eq!(
            summary,
            "Migrated built-in ACP tools to vmux CLI subcommands."
        );
    }

    #[test]
    fn host_summary_falls_back_to_prompt_when_reply_is_empty() {
        let (title, summary) = AgentConversationTitle::summarize_conversation(
            "Fix layout pane resize bug",
            Some("   "),
        )
        .unwrap();

        assert_eq!(title, "Fix layout pane resize bug");
        assert_eq!(summary, "Fix layout pane resize bug");
    }
}
