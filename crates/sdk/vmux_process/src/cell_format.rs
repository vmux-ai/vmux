use std::mem;

use vmux_api::{
    FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE,
    FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE,
    LinkRange, TermColor, TermLine, TermSpan,
};

use crate::grid::CellFlags;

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
            if (flags.0 & cell_flag) != CellFlags::EMPTY {
                out |= bit;
            }
        }
        out
    }
}

struct HyperlinkUri<'a>(&'a str);

impl From<HyperlinkUri<'_>> for bool {
    fn from(uri: HyperlinkUri<'_>) -> Self {
        let trimmed = uri.0.trim();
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

impl<'a> FromIterator<TermLineCell<'a>> for TermLineBuilder {
    fn from_iter<T: IntoIterator<Item = TermLineCell<'a>>>(iter: T) -> Self {
        let mut builder = Self::default();
        for cell in iter {
            if let Some(uri) = cell.hyperlink
                && bool::from(HyperlinkUri(uri))
            {
                let col = cell.col_idx as u16;
                if let Some(last) = builder.links.last_mut()
                    && last.url == uri
                    && last.end_col.saturating_add(1) == col
                {
                    last.end_col = col;
                } else {
                    builder.links.push(LinkRange {
                        start_col: col,
                        end_col: col,
                        url: uri.to_string(),
                    });
                }
            }
            if cell.wide_spacer {
                builder.span_grid_cols += 1;
                continue;
            }
            if cell.fg != builder.cur_fg
                || cell.bg != builder.cur_bg
                || cell.flags != builder.cur_flags
                || cell.underline_color != builder.cur_ul
            {
                if !builder.text.is_empty() {
                    builder.spans.push(TermSpan {
                        text: mem::take(&mut builder.text),
                        fg: mem::replace(&mut builder.cur_fg, cell.fg),
                        bg: mem::replace(&mut builder.cur_bg, cell.bg),
                        flags: mem::replace(&mut builder.cur_flags, cell.flags),
                        col: builder.span_col_start,
                        grid_cols: builder.span_grid_cols,
                        underline_color: mem::replace(&mut builder.cur_ul, cell.underline_color),
                    });
                    builder.span_col_start = cell.col_idx as u16;
                    builder.span_grid_cols = 0;
                } else {
                    builder.cur_fg = cell.fg;
                    builder.cur_bg = cell.bg;
                    builder.cur_flags = cell.flags;
                    builder.cur_ul = cell.underline_color;
                }
            }
            builder.text.push(cell.ch);
            builder.span_grid_cols += 1;
        }
        builder
    }
}

impl From<TermLineBuilder> for TermLine {
    fn from(mut builder: TermLineBuilder) -> Self {
        if !builder.text.is_empty() {
            builder.spans.push(TermSpan {
                text: builder.text,
                fg: builder.cur_fg,
                bg: builder.cur_bg,
                flags: builder.cur_flags,
                col: builder.span_col_start,
                grid_cols: builder.span_grid_cols,
                underline_color: builder.cur_ul,
            });
        }
        Self {
            spans: builder.spans,
            links: builder.links,
        }
    }
}
