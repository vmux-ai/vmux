use vmux_contract::event::StyledSpan;
use vmux_git::event::GitLineStatus;
use vmux_ui::diff::DiffTone;

#[derive(Clone, Copy)]
pub(super) struct GitLineTone(pub(super) GitLineStatus);

impl From<GitLineTone> for DiffTone {
    fn from(tone: GitLineTone) -> Self {
        match tone.0 {
            GitLineStatus::Added => Self::Added,
            GitLineStatus::Modified => Self::Modified,
            GitLineStatus::Deleted => Self::Deleted,
            GitLineStatus::Staged => Self::Staged,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct StyledSpanStyle<'a>(pub(super) &'a StyledSpan);

impl From<StyledSpanStyle<'_>> for String {
    fn from(span: StyledSpanStyle<'_>) -> Self {
        let [red, green, blue] = span.0.fg;
        let mut style = format!("color:rgb({red},{green},{blue});");
        if span.0.bold {
            style.push_str("font-weight:700;");
        }
        if span.0.italic {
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
        let style = String::from(StyledSpanStyle(&StyledSpan {
            text: "x".into(),
            fg: [10, 20, 30],
            bold: true,
            italic: true,
        }));
        assert!(style.contains("color:rgb(10,20,30)"));
        assert!(style.contains("font-weight:700"));
        assert!(style.contains("font-style:italic"));
    }
}
