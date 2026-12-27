use std::path::Path;
use std::time::Duration;

use super::bars::{ByteSize, DurationFormat};
use super::cards::CardRenderer;
use super::{Mascot, TerminalMode, TerminalModeOps};
use crate::tui_theme::TextTitle;

#[derive(Clone, Copy)]
pub(crate) struct SummaryRenderer(pub(crate) TerminalMode);

impl SummaryRenderer {
    pub(crate) fn summary_card(
        self,
        command: &str,
        branch_commit: (Option<&str>, Option<&str>),
        profile: Option<&str>,
        artifact: Option<&Path>,
        free_bytes: Option<u64>,
        elapsed: Duration,
    ) -> String {
        let theme = TerminalModeOps(self.0).theme();
        let (branch, commit) = branch_commit;
        let p = theme.palette();
        let title = format!("ready · {}", DurationFormat(elapsed).short());
        let mut lines = vec![format!(
            "{}  {}",
            theme.accent(Mascot::Celebrate.face(0)),
            theme.bold(&Self::celebration_line(command))
        )];
        let cards = CardRenderer(self.0);
        if let Some(branch) = branch {
            let revision = match commit {
                Some(sha) if sha != branch => format!("{branch} ({sha})"),
                _ => branch.to_owned(),
            };
            lines.push(cards.kv("branch", &revision));
        }
        if let Some(profile) = profile {
            lines.push(cards.kv("profile", profile));
        }
        if let Some(artifact) = artifact {
            lines.push(
                cards.kv(
                    "artifact",
                    &TextTitle(&artifact.display().to_string())
                        .fit_title(TerminalModeOps(self.0).card_width().saturating_sub(15)),
                ),
            );
        }
        if let Some(free) = free_bytes {
            lines.push(cards.kv("storage", &format!("{:.1} GiB free", ByteSize(free).gib())));
        }
        format!(
            "{}\n{}",
            theme.muted("└"),
            cards.card(&title, p.green, &lines)
        )
    }

    fn celebration_line(command: &str) -> String {
        match command {
            "desktop" | "run" => "Vmux Desktop launched".into(),
            "build" => "Build packaged and ready".into(),
            "cache clean" => "Build caches cleaned".into(),
            "cache clean preview" => "Cache preview complete (no caches deleted)".into(),
            "cache status" => "Storage check complete".into(),
            "doctor" => "Toolchain looks healthy".into(),
            "setup" => "Development tools ready".into(),
            "stop" => "Development service stopped".into(),
            "reset-layout" => "Layout reset complete".into(),
            "workflow" => "Workflow completed".into(),
            _ => "Done".into(),
        }
    }
}
