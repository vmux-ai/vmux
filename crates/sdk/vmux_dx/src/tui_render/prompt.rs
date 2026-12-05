use vmux_tui_dom::Theme;

use super::TerminalMode;

impl TerminalMode {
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

    fn sparkle(frame: usize) -> &'static str {
        const FRAMES: [&str; 4] = ["✦", "✧", "·", "✧"];
        FRAMES[(frame / 3) % FRAMES.len()]
    }
}
