use unicode_segmentation::UnicodeSegmentation;

use crate::event::ChatSnapshot;
use crate::tab::Accent;

pub(super) struct ChatPresentation<'a> {
    pub(super) snapshot: &'a mut ChatSnapshot,
    pub(super) transcript_empty: bool,
}

impl<'a> ChatPresentation<'a> {
    pub(super) fn apply(snapshot: &'a mut ChatSnapshot, transcript_empty: bool) {
        let this = Self {
            snapshot,
            transcript_empty,
        };
        this.snapshot.header_name = if this.snapshot.agent_name.is_empty() {
            this.snapshot.agent_id.clone()
        } else {
            this.snapshot.agent_name.clone()
        };
        this.snapshot.page_title = String::from(PresentationTitle {
            generated: &this.snapshot.conversation_title,
            fallback: &this.snapshot.header_name,
        });
        let accent = Accent::from((
            this.snapshot.accent_color.as_str(),
            this.snapshot.agent_id.as_str(),
        ));
        this.snapshot.accent_color = accent.css;
        this.snapshot.accent_rgb = accent.rgb;
        this.snapshot.installing = this.snapshot.status == "installing";
        this.snapshot.installing_splash = this.snapshot.installing && this.transcript_empty;
        this.snapshot.streaming = matches!(this.snapshot.status.as_str(), "streaming" | "awaiting");
        this.snapshot.choice_pending =
            !this.snapshot.choice_options.is_empty() || this.snapshot.approval.is_some();
    }
}

const MAX_TITLE_GRAPHEMES: usize = 64;

struct PresentationTitle<'a> {
    generated: &'a str,
    fallback: &'a str,
}

impl From<PresentationTitle<'_>> for String {
    fn from(title: PresentationTitle<'_>) -> Self {
        for value in [title.generated, title.fallback] {
            let mut normalized = String::new();
            let mut graphemes_written = 0;
            let mut pending_space = false;
            let mut truncated = false;

            for grapheme in value.graphemes(true) {
                if grapheme.chars().all(char::is_whitespace) {
                    pending_space = !normalized.is_empty();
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
                                    | '\u{2060}'..='\u{206F}'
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
                    if graphemes_written >= MAX_TITLE_GRAPHEMES {
                        truncated = true;
                        break;
                    }
                    normalized.push(' ');
                    graphemes_written += 1;
                    pending_space = false;
                }
                if graphemes_written >= MAX_TITLE_GRAPHEMES {
                    truncated = true;
                    break;
                }
                normalized.push_str(&grapheme);
                graphemes_written += 1;
            }

            if truncated {
                if let Some((start, _)) = normalized.grapheme_indices(true).next_back() {
                    normalized.truncate(start);
                }
                normalized.push('…');
            }
            if !normalized.is_empty() {
                return normalized;
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_resolves_title_accent_and_run_flags() {
        let mut snapshot = ChatSnapshot {
            status: "awaiting".into(),
            agent_id: "codex".into(),
            conversation_title: "  Refine model-generated\n summaries  ".into(),
            choice_options: vec!["Continue".into()],
            ..Default::default()
        };

        ChatPresentation::apply(&mut snapshot, true);

        assert_eq!(snapshot.header_name, "codex");
        assert_eq!(snapshot.page_title, "Refine model-generated summaries");
        assert!(snapshot.accent_color.starts_with("rgb("));
        assert!(!snapshot.accent_rgb.is_empty());
        assert!(snapshot.streaming);
        assert!(snapshot.choice_pending);
        assert!(!snapshot.installing_splash);
    }

    #[test]
    fn presentation_sanitizes_and_truncates_generated_titles() {
        let generated = "a".repeat(MAX_TITLE_GRAPHEMES + 10);
        assert!(
            String::from(PresentationTitle {
                generated: &generated,
                fallback: "Codex",
            })
            .ends_with('…')
        );
        assert_eq!(
            String::from(PresentationTitle {
                generated: "Fix \u{202E}\x1b title",
                fallback: "Codex",
            }),
            "Fix title"
        );
        assert_eq!(
            String::from(PresentationTitle {
                generated: "Keep 👩‍💻 and فارسی\u{200C}",
                fallback: "Codex",
            }),
            "Keep 👩‍💻 and فارسی\u{200C}"
        );
    }
}
