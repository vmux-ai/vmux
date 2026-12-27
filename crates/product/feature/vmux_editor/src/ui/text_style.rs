use vmux_contract::event::StyledSpan;
use vmux_git::event::GitLineStatus;
use vmux_ui::diff::DiffTone;

#[derive(Clone, Copy)]
pub(super) struct GitLineTone(pub(super) GitLineStatus);

impl GitLineTone {
    pub(super) const fn tone(self) -> DiffTone {
        match self.0 {
            GitLineStatus::Added => DiffTone::Added,
            GitLineStatus::Modified => DiffTone::Modified,
            GitLineStatus::Deleted => DiffTone::Deleted,
            GitLineStatus::Staged => DiffTone::Staged,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct StyledSpanStyle<'a>(pub(super) &'a StyledSpan);

impl StyledSpanStyle<'_> {
    pub(super) fn css(self) -> String {
        let [red, green, blue] = self.0.fg;
        let mut style = format!("color:rgb({red},{green},{blue});");
        if self.0.bold {
            style.push_str("font-weight:700;");
        }
        if self.0.italic {
            style.push_str("font-style:italic;");
        }
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_style_emits_color_and_emphasis() {
        let style = StyledSpanStyle(&StyledSpan {
            text: "x".into(),
            fg: [10, 20, 30],
            bold: true,
            italic: true,
        })
        .css();
        assert!(style.contains("color:rgb(10,20,30)"));
        assert!(style.contains("font-weight:700"));
        assert!(style.contains("font-style:italic"));
    }
}
