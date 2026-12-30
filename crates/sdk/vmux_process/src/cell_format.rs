use std::mem;

use vmux_api::{
    FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE,
    FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE,
    LinkRange, TermColor, TermLine, TermSpan,
};

use crate::grid::CellFlags;

pub(crate) struct Osc52Payload<'a>(pub(crate) &'a str, pub(crate) usize);

impl From<Osc52Payload<'_>> for String {
    fn from(Osc52Payload(raw, max_bytes): Osc52Payload<'_>) -> Self {
        let mut out = Self::with_capacity(raw.len().min(max_bytes));
        for ch in raw.chars() {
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

#[derive(Clone, Copy)]
pub(crate) struct TermLineCells<'a>(pub(crate) &'a [TermLineCell<'a>]);

impl From<TermLineCells<'_>> for TermLine {
    fn from(TermLineCells(cells): TermLineCells<'_>) -> Self {
        let mut spans = Vec::new();
        let mut links: Vec<LinkRange> = Vec::new();
        let mut text = String::new();
        let mut cur_fg = TermColor::default();
        let mut cur_bg = TermColor::default();
        let mut cur_flags = 0u16;
        let mut cur_ul = None;
        let mut span_col_start = 0u16;
        let mut span_grid_cols = 0u16;
        for cell in cells {
            if let Some(uri) = cell.hyperlink
                && bool::from(HyperlinkUri(uri))
            {
                let col = cell.col_idx as u16;
                if let Some(last) = links.last_mut()
                    && last.url == uri
                    && last.end_col.saturating_add(1) == col
                {
                    last.end_col = col;
                } else {
                    links.push(LinkRange {
                        start_col: col,
                        end_col: col,
                        url: uri.to_string(),
                    });
                }
            }
            if cell.wide_spacer {
                span_grid_cols += 1;
                continue;
            }
            if cell.fg != cur_fg
                || cell.bg != cur_bg
                || cell.flags != cur_flags
                || cell.underline_color != cur_ul
            {
                if !text.is_empty() {
                    spans.push(TermSpan {
                        text: mem::take(&mut text),
                        fg: mem::replace(&mut cur_fg, cell.fg.clone()),
                        bg: mem::replace(&mut cur_bg, cell.bg.clone()),
                        flags: mem::replace(&mut cur_flags, cell.flags),
                        col: span_col_start,
                        grid_cols: span_grid_cols,
                        underline_color: mem::replace(&mut cur_ul, cell.underline_color.clone()),
                    });
                    span_col_start = cell.col_idx as u16;
                    span_grid_cols = 0;
                } else {
                    cur_fg = cell.fg.clone();
                    cur_bg = cell.bg.clone();
                    cur_flags = cell.flags;
                    cur_ul = cell.underline_color.clone();
                }
            }
            text.push(cell.ch);
            span_grid_cols += 1;
        }
        if !text.is_empty() {
            spans.push(TermSpan {
                text,
                fg: cur_fg,
                bg: cur_bg,
                flags: cur_flags,
                col: span_col_start,
                grid_cols: span_grid_cols,
                underline_color: cur_ul,
            });
        }
        Self { spans, links }
    }
}
