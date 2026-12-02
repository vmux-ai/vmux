use std::path::Path;
use std::time::Duration;

use vmux_tui::Theme;

use super::{Mascot, TerminalMode};

impl TerminalMode {
    pub(crate) fn header_card(
        self,
        command: &str,
        branch: Option<&str>,
        profile: Option<&str>,
    ) -> String {
        let theme = self.theme();
        let mut meta = Vec::new();
        if let Some(branch) = branch {
            meta.push(theme.text(branch));
        }
        if let Some(profile) = profile {
            meta.push(theme.muted(profile));
        }
        let suffix = if meta.is_empty() {
            String::new()
        } else {
            format!("  {}", meta.join(&theme.muted(" · ")))
        };
        format!(
            "{}  {}{suffix}\n",
            theme.primary("┌"),
            theme.bold(&format!("vmux {command}"))
        )
    }

    pub(crate) fn summary_card(
        self,
        command: &str,
        branch_commit: (Option<&str>, Option<&str>),
        profile: Option<&str>,
        artifact: Option<&Path>,
        free_bytes: Option<u64>,
        elapsed: Duration,
    ) -> String {
        let theme = self.theme();
        let (branch, commit) = branch_commit;
        let p = theme.palette();
        let title = format!("ready · {}", Self::format_duration(elapsed));
        let mut lines = vec![format!(
            "{}  {}",
            theme.accent(Mascot::Celebrate.face(0)),
            theme.bold(&Self::celebration_line(command))
        )];
        if let Some(branch) = branch {
            let revision = match commit {
                Some(sha) if sha != branch => format!("{branch} ({sha})"),
                _ => branch.to_owned(),
            };
            lines.push(self.kv("branch", &revision));
        }
        if let Some(profile) = profile {
            lines.push(self.kv("profile", profile));
        }
        if let Some(artifact) = artifact {
            lines.push(self.kv(
                "artifact",
                &Theme::fit_title(
                    &artifact.display().to_string(),
                    self.card_width().saturating_sub(15),
                ),
            ));
        }
        if let Some(free) = free_bytes {
            lines.push(self.kv("storage", &format!("{:.1} GiB free", Self::gib(free))));
        }
        format!(
            "{}\n{}",
            theme.muted("└"),
            self.card(&title, p.green, &lines)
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
            _ => "Done".into(),
        }
    }
}
