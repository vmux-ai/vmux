use std::path::Path;
use std::time::Duration;

use super::bars::{ByteSize, DurationFormat};
use super::cards::CardRenderer;
use super::{Mascot, TerminalMode};
use crate::tui_theme::{TextTitle, Theme, ThemeSurface};

impl
    From<(
        TerminalMode,
        &str,
        (Option<&str>, Option<&str>),
        Option<&str>,
        Option<&Path>,
        Option<u64>,
        Duration,
    )> for CardRenderer
{
    fn from(
        (mode, command, (branch, commit), profile, artifact, free_bytes, elapsed): (
            TerminalMode,
            &str,
            (Option<&str>, Option<&str>),
            Option<&str>,
            Option<&Path>,
            Option<u64>,
            Duration,
        ),
    ) -> Self {
        let theme = Theme::from(mode);
        let p = theme.palette;
        let title = format!("ready · {}", DurationFormat(elapsed));
        let celebration = match command {
            "desktop" | "run" => "Vmux Desktop launched",
            "build" => "Build packaged and ready",
            "cache clean" => "Build caches cleaned",
            "cache clean preview" => "Cache preview complete (no caches deleted)",
            "cache status" => "Storage check complete",
            "doctor" => "Toolchain looks healthy",
            "setup" => "Development tools ready",
            "stop" => "Development service stopped",
            "reset-layout" => "Layout reset complete",
            "workflow" => "Workflow completed",
            _ => "Done",
        };
        let celebrate: &[&str] = Mascot::Celebrate.into();
        let mut lines = vec![format!(
            "{}  {}",
            ThemeSurface::Accent(theme, celebrate[0]).to_string(),
            ThemeSurface::Bold(theme, celebration).to_string()
        )];
        let kv = |label: &str, value: &str| {
            let styled = if theme.color {
                format!("\x1b[38;2;{};{};{}m{value}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
            } else {
                value.to_owned()
            };
            format!(
                "  {}  {styled}",
                ThemeSurface::Muted(theme, &format!("{label:<8}"))
            )
        };
        if let Some(branch) = branch {
            let revision = match commit {
                Some(sha) if sha != branch => format!("{branch} ({sha})"),
                _ => branch.to_owned(),
            };
            lines.push(kv("branch", &revision));
        }
        if let Some(profile) = profile {
            lines.push(kv("profile", profile));
        }
        if let Some(artifact) = artifact {
            let max_w = usize::from(mode.width).clamp(56, 86).saturating_sub(15);
            lines.push(kv(
                "artifact",
                &format!("{:.max_w$}", TextTitle(&artifact.display().to_string())),
            ));
        }
        if let Some(free) = free_bytes {
            lines.push(kv(
                "storage",
                &format!("{:.1} GiB free", f64::from(ByteSize(free))),
            ));
        }
        Self {
            mode,
            prefix: "└",
            title,
            title_rgb: p.green,
            lines,
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct SummaryRenderer(pub(crate) TerminalMode);

#[cfg(test)]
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
        String::from(CardRenderer::from((
            self.0,
            command,
            branch_commit,
            profile,
            artifact,
            free_bytes,
            elapsed,
        )))
    }
}
