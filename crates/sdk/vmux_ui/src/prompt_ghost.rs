use std::fmt::{self, Write as _};

pub use component::PromptGhost;

const PROMPT_PAUSE_TICKS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptTypewriter {
    examples: &'static [&'static str],
    index: usize,
    typed: usize,
}

impl From<(&'static [&'static str], usize)> for PromptTypewriter {
    fn from((examples, candidate): (&'static [&'static str], usize)) -> Self {
        let index = if examples.len() <= 1 {
            0
        } else {
            candidate.min(examples.len() - 1)
        };
        Self {
            examples,
            index,
            typed: 0,
        }
    }
}

impl From<(PromptTypewriter, usize)> for PromptTypewriter {
    fn from((mut current, candidate): (PromptTypewriter, usize)) -> Self {
        if current.examples.is_empty() {
            return current;
        }
        let full = current
            .examples
            .get(current.index)
            .copied()
            .unwrap_or_default()
            .chars()
            .count();
        if current.typed < full + PROMPT_PAUSE_TICKS {
            current.typed += 1;
            return current;
        }
        current.typed = 0;
        let len = current.examples.len();
        current.index = if len <= 1 {
            0
        } else {
            let next = candidate.min(len - 1);
            if current.index == next {
                (next + 1) % len
            } else {
                next
            }
        };
        current
    }
}

impl fmt::Display for PromptTypewriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let example = self.examples.get(self.index).copied().unwrap_or_default();
        for ch in example.chars().take(self.typed) {
            f.write_char(ch)?;
        }
        Ok(())
    }
}

pub const AGENT_PROMPT_EXAMPLES: &[&str] = &[
    "Find me the best flight from Paris to Tokyo next month",
    "Find a quiet hotel with AC near central Paris for this weekend",
    "Plan a five-day food and culture trip through Kyoto",
    "Build me a relaxed weekend itinerary for Lisbon",
    "Compare rail passes for a two-week trip around Europe",
    "Find highly rated restaurants nearby with vegetarian options",
    "Research the visa requirements for my next international trip",
    "Create a lightweight packing list for a ten-day winter trip",
    "Plan a scenic road trip from San Francisco to Portland",
    "Compare the best neighborhoods for a month-long stay in Tokyo",
    "Find quiet coworking spaces with day passes and fast Wi-Fi",
    "Plan a memorable surprise birthday weekend on a sensible budget",
    "Build a healthy weekly meal plan and shopping list for two",
    "Turn this grocery budget into affordable meals for the week",
    "Create a beginner workout plan I can do at home in 30 minutes",
    "Make a six-week study plan for conversational Japanese",
    "Compare the best noise-canceling headphones under $300",
    "Find an ergonomic standing desk setup for a small apartment",
    "Research the best compact camera for travel and street photography",
    "Compare lightweight laptops for coding, travel, and battery life",
    "Summarize these PDFs and extract the decisions and action items",
    "Turn my meeting notes into a clear project plan with owners",
    "Draft a concise follow-up email from these scattered notes",
    "Organize my Downloads folder into a clean, useful structure",
    "Find duplicate photos and help me safely clean them up",
    "Analyze this CSV and explain the most important trends",
    "Turn these receipts into a categorized expense report",
    "Build a landing site for my new restaurant — make it themeable",
    "Prototype a clean dashboard from this product brief",
    "Debug the failing tests and explain the root cause",
    "Explain how this codebase works and where I should start",
    "Refactor this module without changing its behavior",
    "Add the requested feature and verify the important edge cases",
    "Review my staged changes for bugs, security, and maintainability",
    "Open a PR for my staged changes",
    "Generate release notes from the changes since the last version",
    "Investigate these application logs and find the likely failure",
    "Find the performance bottleneck and propose the smallest fix",
    "Update outdated dependencies and resolve compatibility issues",
    "Set up this project locally and verify the development workflow",
    "Automate this repetitive workflow with a reliable script",
    "Research my competitors and summarize their positioning",
    "Create a launch plan for this product with milestones and risks",
    "Turn this rough brief into a prioritized execution checklist",
    "Find the latest reliable information and summarize the sources",
    "Compare my subscriptions and identify easy ways to save money",
    "Design a comfortable home office setup for a tight space",
    "Create a realistic monthly budget from these transactions",
];

pub const TERMINAL_PROMPT_EXAMPLES: &[&str] = &[
    "git status --short",
    "rg \"TODO|FIXME\" .",
    "find . -type f -size +100M",
    "git log --oneline -10",
];

mod component {
    use dioxus::prelude::*;

    use super::{AGENT_PROMPT_EXAMPLES, PromptTypewriter, TERMINAL_PROMPT_EXAMPLES};
    use crate::platform::Platform;

    #[component]
    pub fn PromptGhost(accent_bg: String, terminal: bool) -> Element {
        let examples = if terminal {
            TERMINAL_PROMPT_EXAMPLES
        } else {
            AGENT_PROMPT_EXAMPLES
        };
        let pick_index = |len: usize| -> usize {
            #[cfg(target_arch = "wasm32")]
            {
                let pick = (js_sys::Math::random() * len as f64) as usize;
                pick.checked_rem(len).unwrap_or(0)
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                (i64::from(Platform::Now) as usize)
                    .checked_rem(len)
                    .unwrap_or(0)
            }
        };
        let mut last_terminal = use_signal(|| terminal);
        let mut typewriter =
            use_signal(|| PromptTypewriter::from((examples, pick_index(examples.len()))));

        if *last_terminal.peek() != terminal {
            last_terminal.set(terminal);
            typewriter.set(PromptTypewriter::from((
                examples,
                pick_index(examples.len()),
            )));
        }

        use_future(move || async move {
            loop {
                Platform::Sleep(50).await;
                let current = *typewriter.peek();
                let candidate = pick_index(current.examples.len());
                typewriter.set(PromptTypewriter::from((current, candidate)));
            }
        });

        let shown = typewriter().to_string();
        let ghost_class = if terminal {
            "w-80 whitespace-pre-wrap break-words font-mono text-sm text-muted-foreground/50"
        } else {
            "flex max-w-full items-center whitespace-nowrap text-[15px] leading-6 text-muted-foreground/50"
        };
        let caret_class = if terminal {
            format!(
                "ml-px inline-block h-3.5 w-1.5 animate-prompt-caret align-middle motion-reduce:animate-none {accent_bg}"
            )
        } else {
            format!(
                "ml-px h-5 w-px shrink-0 animate-prompt-caret motion-reduce:animate-none {accent_bg}"
            )
        };
        rsx! {
            div {
                class: "{ghost_class}",
                span { class: if terminal { "" } else { "min-w-0 truncate" }, "{shown}" }
                span { class: "{caret_class}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLES: &[&str] = &["abc", "defgh"];

    #[test]
    fn prompt_example_index_never_repeats_current() {
        const FOUR: &[&str] = &["a", "b", "c", "d"];
        for current in 0..4 {
            let mut typewriter = PromptTypewriter::from((FOUR, current));
            for _ in 0..=1 + PROMPT_PAUSE_TICKS {
                typewriter = PromptTypewriter::from((typewriter, current));
            }
            assert_ne!(typewriter.index, current);
        }
    }

    #[test]
    fn prompt_typewriter_resets_after_pause() {
        let mut typewriter = PromptTypewriter::from((EXAMPLES, 0));
        let full = EXAMPLES[0].chars().count();
        for _ in 0..full + PROMPT_PAUSE_TICKS {
            typewriter = PromptTypewriter::from((typewriter, 0));
        }
        assert_eq!(typewriter.to_string(), "abc");

        typewriter = PromptTypewriter::from((typewriter, 1));
        assert_eq!(typewriter.to_string(), "");
        assert_eq!(typewriter.index, 1);
    }

    #[test]
    fn prompt_examples_match_terminal_mode_and_length() {
        let agent = PromptTypewriter::from((AGENT_PROMPT_EXAMPLES, 0));
        let terminal = PromptTypewriter::from((TERMINAL_PROMPT_EXAMPLES, 0));
        assert_eq!(agent.examples.len(), AGENT_PROMPT_EXAMPLES.len());
        assert_eq!(terminal.examples.len(), TERMINAL_PROMPT_EXAMPLES.len());
        assert_ne!(agent.examples.len(), terminal.examples.len());
    }

    #[test]
    fn prompt_typewriter_handles_empty_examples_without_panicking() {
        let mut typewriter = PromptTypewriter::from((&[][..], 0));
        assert!(typewriter.to_string().is_empty());
        typewriter = PromptTypewriter::from((typewriter, 0));
        assert!(typewriter.to_string().is_empty());
    }
}
