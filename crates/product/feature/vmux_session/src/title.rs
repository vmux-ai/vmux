use std::iter;

use unicode_segmentation::UnicodeSegmentation;
use vmux_api::session::Message;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationTitle(String);

impl AsRef<str> for ConversationTitle {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<ConversationTitle> for String {
    fn from(title: ConversationTitle) -> Self {
        title.0
    }
}

impl From<(&[Message], &str)> for ConversationTitle {
    fn from((messages, fallback): (&[Message], &str)) -> Self {
        const MAX_GRAPHEMES: usize = 44;
        let candidates = messages
            .iter()
            .filter_map(|message| match message {
                Message::User { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .chain(iter::once(fallback));
        for value in candidates {
            let mut title = String::new();
            let mut graphemes_written = 0;
            let mut pending_space = false;
            let mut truncated = false;

            for grapheme in value.graphemes(true) {
                if grapheme.chars().all(char::is_whitespace) {
                    pending_space = !title.is_empty();
                    continue;
                }
                let grapheme = grapheme
                    .chars()
                    .filter(|character| {
                        !(character.is_control()
                            || matches!(
                                *character,
                                '\u{00AD}'
                                    | '\u{034F}'
                                    | '\u{061C}'
                                    | '\u{180E}'
                                    | '\u{200B}'
                                    | '\u{200E}'..='\u{200F}'
                                    | '\u{202A}'..='\u{202E}'
                                    | '\u{2060}'..='\u{2064}'
                                    | '\u{2066}'..='\u{206F}'
                                    | '\u{FEFF}'
                                    | '\u{FFF9}'..='\u{FFFB}'
                                    | '\u{1BCA0}'..='\u{1BCA3}'
                            ))
                    })
                    .collect::<String>();
                if grapheme.is_empty() {
                    continue;
                }
                if pending_space {
                    if graphemes_written >= MAX_GRAPHEMES {
                        truncated = true;
                        break;
                    }
                    title.push(' ');
                    graphemes_written += 1;
                    pending_space = false;
                }
                if graphemes_written >= MAX_GRAPHEMES {
                    truncated = true;
                    break;
                }
                title.push_str(&grapheme);
                graphemes_written += 1;
            }

            if truncated {
                if let Some((start, _)) = title.grapheme_indices(true).next_back() {
                    title.truncate(start);
                }
                title.push('…');
            }
            if !title.is_empty() {
                return Self(title);
            }
        }
        Self(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_uses_the_first_user_prompt() {
        let messages = vec![
            Message::user("  Show me something fun.\n in terminal  "),
            Message::Assistant { blocks: Vec::new() },
            Message::user("later"),
        ];
        assert_eq!(
            ConversationTitle::from((messages.as_slice(), "Codex")).as_ref(),
            "Show me something fun. in terminal"
        );
    }

    #[test]
    fn title_falls_back_and_sanitizes() {
        assert_eq!(
            ConversationTitle::from((&[][..], "Codex")).as_ref(),
            "Codex"
        );
        assert_eq!(
            ConversationTitle::from((&[Message::user("Fix \u{202e}\x1b title")][..], "Codex"))
                .as_ref(),
            "Fix title"
        );
    }
}
