use super::bars::{BarRenderer, ByteSize};
use super::cards::CardRenderer;
use super::text::TextWrap;
use super::{TerminalMode, TerminalModeOps};
use crate::tui_theme::TextMeasure;

#[derive(Clone, Copy)]
pub(crate) struct PromptRenderer(pub(crate) TerminalMode);

impl PromptRenderer {
    pub(crate) fn error_card(self, message: &str, hint: Option<&str>) -> String {
        let theme = TerminalModeOps(self.0).theme();
        let p = theme.palette();
        let mut lines = Vec::new();
        let wrap = TerminalModeOps(self.0)
            .card_width()
            .saturating_sub(6)
            .max(24);
        for chunk in TextWrap(message).lines(wrap) {
            lines.push(theme.text(&chunk));
        }
        if let Some(hint) = hint {
            lines.push(String::new());
            for (index, chunk) in TextWrap(hint)
                .lines(wrap.saturating_sub(6))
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
        CardRenderer(self.0).card("vmux error", p.red, &lines)
    }

    pub(crate) fn clean_prompt(
        self,
        frame: usize,
        apply_selected: bool,
        reclaimable_count: usize,
        free_bytes: u64,
        cache_bytes: u64,
    ) -> String {
        if self.0.width < 56 {
            let choice = if apply_selected {
                "[Apply]/Keep"
            } else {
                "Apply/[Keep]"
            };
            let line = format!(
                "Clean {reclaimable_count} caches ({:.1} GiB)? {choice}",
                ByteSize(cache_bytes).gib()
            );
            return format!(
                "{}\n",
                TextMeasure(&line).truncate_ellipsis(usize::from(self.0.width).max(1))
            );
        }
        let theme = TerminalModeOps(self.0).theme();
        let p = theme.palette();
        let gauge = BarRenderer(self.0).storage_gauge(free_bytes, cache_bytes, 16);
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
                theme.green(&format!("{:.1} GiB", ByteSize(free_bytes).gib())),
                theme.muted(&format!("{:.1} GiB", ByteSize(cache_bytes).gib()))
            ),
            String::new(),
            format!("   {apply_btn}     {keep_btn}"),
            theme.muted("   ←/→ switch · y/n · ↵ confirm · esc cancel"),
        ];
        CardRenderer(self.0).card("cache clean", p.gold, &lines)
    }

    fn sparkle(frame: usize) -> &'static str {
        const FRAMES: [&str; 4] = ["✦", "✧", "·", "✧"];
        FRAMES[(frame / 3) % FRAMES.len()]
    }
}
