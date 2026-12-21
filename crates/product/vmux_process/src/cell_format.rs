use alacritty_terminal::term::cell::Flags as CellFlags;
use vmux_ecs::event::{
    FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE,
    FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE,
    LinkRange, TermColor, TermLine, TermSpan,
};

pub(crate) struct Osc52Payload<'a>(pub(crate) &'a str);

impl Osc52Payload<'_> {
    pub(crate) fn sanitize(self, max_bytes: usize) -> String {
        let mut out = String::with_capacity(self.0.len().min(max_bytes));
        for ch in self.0.chars() {
            if ch == '\0' {
                continue;
            }
            if out.len() + ch.len_utf8() > max_bytes {
                break;
            }
            out.push(ch);
        }
        out
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TermCellFlags(pub(crate) CellFlags);

impl From<TermCellFlags> for u16 {
    fn from(flags: TermCellFlags) -> Self {
        let pairs = [
            (CellFlags::BOLD, FLAG_BOLD),
            (CellFlags::ITALIC, FLAG_ITALIC),
            (CellFlags::UNDERLINE, FLAG_UNDERLINE),
            (CellFlags::STRIKEOUT, FLAG_STRIKETHROUGH),
            (CellFlags::DIM, FLAG_DIM),
            (CellFlags::INVERSE, FLAG_INVERSE),
            (CellFlags::HIDDEN, FLAG_HIDDEN),
            (CellFlags::UNDERCURL, FLAG_UNDERCURL),
            (CellFlags::DOUBLE_UNDERLINE, FLAG_DOUBLE_UNDERLINE),
            (CellFlags::DOTTED_UNDERLINE, FLAG_DOTTED_UNDERLINE),
            (CellFlags::DASHED_UNDERLINE, FLAG_DASHED_UNDERLINE),
        ];
        let mut out = 0u16;
        for (cell_flag, bit) in pairs {
            if flags.0.contains(cell_flag) {
                out |= bit;
            }
        }
        out
    }
}

struct HyperlinkUri<'a>(&'a str);

impl HyperlinkUri<'_> {
    fn is_allowed(&self) -> bool {
        let trimmed = self.0.trim();
        if trimmed.is_empty() || trimmed.len() > 4096 {
            return false;
        }
        if let Some((scheme, _)) = trimmed.split_once("://") {
            return scheme.eq_ignore_ascii_case("http")
                || scheme.eq_ignore_ascii_case("https")
                || scheme.eq_ignore_ascii_case("file")
                || scheme.eq_ignore_ascii_case("vmux");
        }
        trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
    }
}

pub(crate) struct TermLineCell<'a> {
    pub(crate) col_idx: usize,
    pub(crate) ch: char,
    pub(crate) fg: TermColor,
    pub(crate) bg: TermColor,
    pub(crate) flags: u16,
    pub(crate) underline_color: Option<TermColor>,
    pub(crate) wide_spacer: bool,
    pub(crate) hyperlink: Option<&'a str>,
}

#[derive(Default)]
pub(crate) struct TermLineBuilder {
    spans: Vec<TermSpan>,
    links: Vec<LinkRange>,
    text: String,
    cur_fg: TermColor,
    cur_bg: TermColor,
    cur_flags: u16,
    cur_ul: Option<TermColor>,
    span_col_start: u16,
    span_grid_cols: u16,
}

impl TermLineBuilder {
    pub(crate) fn push(&mut self, cell: TermLineCell<'_>) {
        if let Some(uri) = cell.hyperlink
            && HyperlinkUri(uri).is_allowed()
        {
            let col = cell.col_idx as u16;
            if let Some(last) = self.links.last_mut()
                && last.url == uri
                && last.end_col.saturating_add(1) == col
            {
                last.end_col = col;
            } else {
                self.links.push(LinkRange {
                    start_col: col,
                    end_col: col,
                    url: uri.to_string(),
                });
            }
        }
        if cell.wide_spacer {
            self.span_grid_cols += 1;
            return;
        }
        if cell.fg != self.cur_fg
            || cell.bg != self.cur_bg
            || cell.flags != self.cur_flags
            || cell.underline_color != self.cur_ul
        {
            if !self.text.is_empty() {
                self.spans.push(TermSpan {
                    text: std::mem::take(&mut self.text),
                    fg: std::mem::replace(&mut self.cur_fg, cell.fg),
                    bg: std::mem::replace(&mut self.cur_bg, cell.bg),
                    flags: std::mem::replace(&mut self.cur_flags, cell.flags),
                    col: self.span_col_start,
                    grid_cols: self.span_grid_cols,
                    underline_color: std::mem::replace(&mut self.cur_ul, cell.underline_color),
                });
                self.span_col_start = cell.col_idx as u16;
                self.span_grid_cols = 0;
            } else {
                self.cur_fg = cell.fg;
                self.cur_bg = cell.bg;
                self.cur_flags = cell.flags;
                self.cur_ul = cell.underline_color;
            }
        }
        self.text.push(cell.ch);
        self.span_grid_cols += 1;
    }

    pub(crate) fn finish(mut self) -> TermLine {
        if !self.text.is_empty() {
            self.spans.push(TermSpan {
                text: self.text,
                fg: self.cur_fg,
                bg: self.cur_bg,
                flags: self.cur_flags,
                col: self.span_col_start,
                grid_cols: self.span_grid_cols,
                underline_color: self.cur_ul,
            });
        }
        TermLine {
            spans: self.spans,
            links: self.links,
        }
    }
}
