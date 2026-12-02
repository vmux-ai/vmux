use std::path::Path;
use std::time::Duration;

use vmux_tui::{Rgb, Theme};

use crate::policy::GIB;
use crate::tui_render::{Mascot, NoticeStyle, TerminalMode};

impl TerminalMode {
    pub(crate) fn pane_box(
        self,
        title: &str,
        badge: &str,
        focused: bool,
        width: usize,
        height: usize,
        rows: &[String],
    ) -> Vec<String> {
        let theme = self.theme();
        let w = width.max(18);
        let inner = w.saturating_sub(2);
        let p = theme.palette();
        let border_rgb = if focused { p.primary } else { p.muted };
        let title_styled = if focused {
            theme.fg_bold(p.fg, title)
        } else {
            theme.muted(title)
        };
        let badge_styled = if focused {
            theme.fg(p.primary, badge)
        } else {
            theme.muted(badge)
        };
        let header_content = if badge.is_empty() {
            format!(" {title_styled} ")
        } else {
            format!(" {badge_styled} {title_styled} ")
        };
        let header_w = Theme::display_width(&header_content);
        let fill = w.saturating_sub(3 + header_w);
        let top = format!(
            "{}{header_content}{}",
            theme.fg(border_rgb, "╭─"),
            theme.fg(border_rgb, &format!("{}╮", "─".repeat(fill)))
        );
        let body_rows = height.saturating_sub(2);
        let mut out = Vec::with_capacity(height);
        out.push(top);
        for index in 0..body_rows {
            let line = rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = Theme::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Theme::display_width(&fitted));
            out.push(format!(
                "{}{fitted}{}{}",
                theme.fg(border_rgb, "│"),
                " ".repeat(pad),
                theme.fg(border_rgb, "│")
            ));
        }
        out.push(theme.fg(border_rgb, &format!("╰{}╯", "─".repeat(inner))));
        out
    }

    pub(crate) fn card(self, title: &str, title_rgb: Rgb, lines: &[String]) -> String {
        let theme = self.theme();
        let total = self.card_width();
        let inner = total.saturating_sub(4);
        let title_plain = format!(" {title} ");
        let fill = total.saturating_sub(3 + Theme::display_width(&title_plain));
        let mut out = String::new();
        out.push_str(&theme.muted("╭─"));
        out.push_str(&theme.fg_bold(title_rgb, &title_plain));
        out.push_str(&theme.muted(&format!("{}╮\n", "─".repeat(fill))));
        for line in lines {
            let trimmed = Theme::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Theme::display_width(&trimmed));
            out.push_str(&theme.muted("│"));
            out.push(' ');
            out.push_str(&trimmed);
            out.push_str(&" ".repeat(pad));
            out.push(' ');
            out.push_str(&theme.muted("│"));
            out.push('\n');
        }
        out.push_str(&theme.muted(&format!("╰{}╯\n", "─".repeat(total.saturating_sub(2)))));
        out
    }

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

    pub(crate) fn active_line(
        self,
        frame: usize,
        completed: usize,
        total: usize,
        step_name: &str,
        elapsed: Duration,
        detail: Option<&str>,
    ) -> String {
        let theme = self.theme();
        let spinner = theme.primary(Self::spinner(frame));
        let bar = self.gradient_bar(completed, total, 16, frame);
        let label = theme.bold(step_name);
        let timer = theme.muted(&Self::format_duration(elapsed));
        let hint = match detail {
            Some(text) if !text.is_empty() => format!("  {}", theme.muted(text)),
            _ => String::new(),
        };
        let count = if total > 0 {
            let current = (completed + 1).min(total);
            let pct = (completed * 100) / total;
            format!(" {}", theme.muted(&format!("{current}/{total} {pct:>2}%")))
        } else {
            String::new()
        };
        let raw = format!(
            "{}  {spinner} {bar}{count}  {label}{hint}  {timer}",
            theme.muted("│")
        );
        Theme::truncate_ellipsis(&raw, usize::from(self.width))
    }

    pub(crate) fn step_banner(self, completed: usize, total: usize, step_name: &str) -> String {
        let theme = self.theme();
        let badge = if total > 0 {
            let current = (completed + 1).min(total);
            theme.primary(&format!("[{current}/{total}]"))
        } else {
            theme.primary("▸")
        };
        format!(
            "{}\n{}  {badge} {}  {}\n",
            theme.muted("│"),
            theme.muted("├"),
            theme.bold(step_name),
            theme.muted(Mascot::from_step_name(step_name).quip())
        )
    }

    pub(crate) fn step_done_line(
        self,
        step_name: &str,
        detail: Option<&str>,
        elapsed: Duration,
    ) -> String {
        let theme = self.theme();
        let node = theme.green("✓");
        let timer = theme.muted(&Self::format_duration(elapsed));
        match detail {
            Some(detail) if !detail.is_empty() => {
                format!(
                    "{}  {node} {}  {}  {timer}\n",
                    theme.muted("│"),
                    theme.text(step_name),
                    theme.muted(detail)
                )
            }
            _ => format!(
                "{}  {node} {}  {timer}\n",
                theme.muted("│"),
                theme.text(step_name)
            ),
        }
    }

    pub(crate) fn step_fail_line(self, step_name: &str, elapsed: Duration) -> String {
        let theme = self.theme();
        let node = theme.red("✗");
        let timer = theme.muted(&Self::format_duration(elapsed));
        format!(
            "{}  {node} {}  {timer}\n",
            theme.muted("│"),
            theme.red(step_name)
        )
    }

    pub(crate) fn notice_line(self, tone: NoticeStyle, text: &str) -> String {
        let theme = self.theme();
        let (glyph, styled) = match tone {
            NoticeStyle::Info => (theme.primary("·"), theme.text(text)),
            NoticeStyle::Warning => (theme.gold("!"), theme.gold(text)),
            NoticeStyle::Detail => (theme.muted("·"), theme.muted(text)),
        };
        format!("{}  {glyph} {styled}\n", theme.muted("│"))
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

    pub(crate) fn error_card(self, message: &str, hint: Option<&str>) -> String {
        let theme = self.theme();
        let p = theme.palette();
        let mut lines = Vec::new();
        let wrap = self.card_width().saturating_sub(6).max(24);
        for chunk in Self::wrap_text(message, wrap) {
            lines.push(theme.text(&chunk));
        }
        if let Some(hint) = hint {
            lines.push(String::new());
            for (index, chunk) in Self::wrap_text(hint, wrap.saturating_sub(6))
                .into_iter()
                .enumerate()
            {
                if index == 0 {
                    lines.push(format!("{} {}", theme.gold("try"), theme.muted(&chunk)));
                } else {
                    lines.push(format!("    {}", theme.muted(&chunk)));
                }
            }
        }
        self.card("vmux error", p.red, &lines)
    }

    pub(crate) fn clean_prompt(
        self,
        frame: usize,
        apply_selected: bool,
        reclaimable_count: usize,
        free_bytes: u64,
        cache_bytes: u64,
    ) -> String {
        if self.width < 56 {
            let choice = if apply_selected {
                "[Apply]/Keep"
            } else {
                "Apply/[Keep]"
            };
            let line = format!(
                "Clean {reclaimable_count} caches ({:.1} GiB)? {choice}",
                Self::gib(cache_bytes)
            );
            return format!(
                "{}\n",
                Theme::truncate_ellipsis(&line, usize::from(self.width).max(1))
            );
        }
        let theme = self.theme();
        let p = theme.palette();
        let gauge = self.storage_gauge(free_bytes, cache_bytes, 16);
        let apply_btn = if apply_selected {
            theme.fg_bold(p.green, "› Apply cleanup")
        } else {
            theme.muted("  Apply cleanup")
        };
        let keep_btn = if !apply_selected {
            theme.fg_bold(p.primary, "› Keep preview")
        } else {
            theme.muted("  Keep preview")
        };
        let plural = if reclaimable_count == 1 {
            "item"
        } else {
            "items"
        };
        let sparkle = theme.accent(Self::sparkle(frame));
        let lines = vec![
            format!(
                "{sparkle}  {} reclaimable cache {plural}",
                theme.bold(&reclaimable_count.to_string())
            ),
            format!(
                "   {gauge}  {} free · {} caches",
                theme.green(&format!("{:.1} GiB", Self::gib(free_bytes))),
                theme.muted(&format!("{:.1} GiB", Self::gib(cache_bytes)))
            ),
            String::new(),
            format!("   {apply_btn}     {keep_btn}"),
            theme.muted("   ←/→ switch · y/n · ↵ confirm · esc cancel"),
        ];
        self.card("cache clean", p.gold, &lines)
    }

    pub(crate) fn gradient_bar(
        self,
        completed: usize,
        total: usize,
        width: usize,
        frame: usize,
    ) -> String {
        let theme = self.theme();
        let p = theme.palette();
        let mut bar = String::new();
        let pulse = frame % width.max(1);
        let filled = ((completed.min(total)) * width)
            .checked_div(total)
            .unwrap_or(0);
        for index in 0..width {
            let rgb = p
                .primary
                .lerp(p.accent, index, width.saturating_sub(1).max(1));
            if total == 0 {
                let dist = index.abs_diff(pulse);
                let glyph = if dist <= 1 {
                    theme.fg(rgb, "━")
                } else {
                    theme.muted("─")
                };
                bar.push_str(&glyph);
            } else if index < filled {
                bar.push_str(&theme.fg(rgb, "━"));
            } else if index == filled && completed < total {
                bar.push_str(&theme.fg(rgb, "╸"));
            } else {
                bar.push_str(&theme.muted("─"));
            }
        }
        bar
    }

    pub(crate) fn storage_gauge(self, free_bytes: u64, cache_bytes: u64, width: usize) -> String {
        let theme = self.theme();
        let total = free_bytes.saturating_add(cache_bytes).max(1);
        let cache_cells = ((cache_bytes.saturating_mul(width as u64)) / total) as usize;
        let cache_cells = cache_cells.min(width);
        let free_cells = width.saturating_sub(cache_cells);
        format!(
            "{}{}",
            theme.gold(&"━".repeat(cache_cells)),
            theme.muted(&"─".repeat(free_cells))
        )
    }

    pub(crate) fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
        let limit = max_width.max(1);
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let mut current = String::new();
            let mut current_w = 0usize;
            for word in paragraph.split_whitespace() {
                let word_w = Theme::display_width(word);
                if word_w > limit {
                    if !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                    }
                    let mut chunk = String::new();
                    let mut chunk_w = 0usize;
                    for ch in word.chars() {
                        let cw = Theme::char_width(ch).max(1);
                        if chunk_w + cw > limit && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
                            chunk_w = 0;
                        }
                        chunk.push(ch);
                        chunk_w += cw;
                    }
                    current = chunk;
                    current_w = chunk_w;
                } else if current.is_empty() {
                    current.push_str(word);
                    current_w = word_w;
                } else if current_w + 1 + word_w <= limit {
                    current.push(' ');
                    current.push_str(word);
                    current_w += 1 + word_w;
                } else {
                    lines.push(current);
                    current = word.to_owned();
                    current_w = word_w;
                }
            }
            if !current.is_empty() || lines.is_empty() {
                lines.push(current);
            }
        }
        lines
    }

    fn kv(self, label: &str, value: &str) -> String {
        let theme = self.theme();
        format!(
            "  {}  {}",
            theme.muted(&format!("{label:<8}")),
            theme.text(value)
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

    fn spinner(frame: usize) -> &'static str {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        FRAMES[frame % FRAMES.len()]
    }

    fn sparkle(frame: usize) -> &'static str {
        const FRAMES: [&str; 4] = ["✦", "✧", "·", "✧"];
        FRAMES[(frame / 3) % FRAMES.len()]
    }

    fn format_duration(duration: Duration) -> String {
        let millis = duration.as_millis();
        if millis < 1000 {
            return format!("{:.1}s", millis as f64 / 1000.0);
        }
        let secs = duration.as_secs();
        if secs < 60 {
            return format!("{:.1}s", duration.as_secs_f64());
        }
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    }

    pub(crate) fn gib(bytes: u64) -> f64 {
        bytes as f64 / GIB as f64
    }

    pub(crate) fn compact_path(path: &Path, max_width: usize) -> String {
        let shortened = std::env::var_os("HOME")
            .and_then(|home| {
                let rel = path.strip_prefix(Path::new(&home)).ok()?;
                if rel.as_os_str().is_empty() {
                    Some("~".to_owned())
                } else {
                    Some(format!("~/{}", rel.display()))
                }
            })
            .unwrap_or_else(|| path.display().to_string());
        Theme::fit_title(&shortened, max_width)
    }
}
