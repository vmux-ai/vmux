use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub fn word_highlight_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        if rows == 0 {
            return Vec::new();
        }
        const MAX_HIGHLIGHT_NEEDLE: usize = 256;
        let word = self.primary().range();
        if word.is_empty() || word.end - word.start > MAX_HIGHLIGHT_NEEDLE {
            return Vec::new();
        }
        let first_line = first as usize;
        let last_line = (first_line + rows as usize)
            .min(crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines());
        if first_line >= last_line {
            return Vec::new();
        }
        let band_start =
            crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(first_line);
        let band_end =
            if last_line >= crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines() {
                crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars()
            } else {
                crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(last_line)
            };
        let needle: Vec<char> = self.buffer.rope.slice(word).chars().collect();
        if needle.iter().any(|&ch| ch == '\n' || ch == '\r') {
            return Vec::new();
        }
        let band: Vec<char> = self
            .buffer
            .rope
            .slice(band_start..band_end)
            .chars()
            .collect();

        let mut out = Vec::new();
        let mut at = 0;
        while at + needle.len() <= band.len() {
            let found = band[at..at + needle.len()] == needle[..];
            let absolute = band_start + at;
            if found {
                let (line, column) =
                    crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(absolute);
                let line_start =
                    crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: self.vis_col(line_start, column),
                    end: self.vis_col(line_start, absolute + needle.len() - line_start),
                });
                at += needle.len();
                continue;
            }
            at += 1;
        }
        out
    }

    pub fn search_spans(
        &self,
        matches: &[std::ops::Range<usize>],
        first: u32,
        rows: u16,
    ) -> Vec<SelSpan> {
        if !self.search.highlight || rows == 0 {
            return Vec::new();
        }
        let last_line = first as usize + rows as usize;
        let above = matches.partition_point(|m| {
            crate::host::edit::buffer::TextBufferOps(self.buffer)
                .char_to_coords(m.end)
                .0
                < first as usize
        });
        let mut out = Vec::new();
        for m in matches[above..].iter().cloned() {
            let (l0, _) =
                crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(m.start);
            if l0 >= last_line {
                break;
            }
            let (l1, _) =
                crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(m.end);
            for line in l0..=l1 {
                if line < first as usize || line >= last_line {
                    continue;
                }
                let ls = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
                let llen =
                    crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
                let sc = if line == l0 { m.start - ls } else { 0 };
                let ec = if line == l1 { m.end - ls } else { llen };
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: self.vis_col(ls, sc),
                    end: self.vis_col(ls, ec),
                });
            }
        }
        out
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn select_object(
        &mut self,
        obj: crate::edit::TextObject,
    ) -> (bool, Option<RegisterValue>) {
        if let Some(r) = obj.resolve(&self.buffer, self.primary().head)
            && r.start < r.end
        {
            self.set_active(Selection {
                anchor: r.start,
                head: crate::host::edit::buffer::BufferOps(&self.buffer).prev_grapheme(r.end),
            });
        }
        (false, None)
    }

    pub(crate) fn select_occurrences(&mut self) -> (bool, Option<RegisterValue>) {
        self.select_all_occurrences();
        (false, None)
    }

    pub fn select_all_occurrences(&mut self) {
        let Some((under_caret, found)) = self.word_occurrences() else {
            return;
        };
        self.carets.active = found
            .iter()
            .position(|range| range.start == under_caret.start)
            .unwrap_or(0);
        self.carets.selections = found
            .into_iter()
            .map(|range| Selection {
                anchor: range.start,
                head: range.end,
            })
            .collect();
    }

    pub fn toggle_caret(&mut self, at: usize) {
        let at = at.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
        if let Some(index) = self.carets.selections.iter().position(|s| s.head == at) {
            if self.carets.selections.len() > 1 {
                self.carets.selections.remove(index);
                self.carets.active = self
                    .carets
                    .active
                    .saturating_sub((self.carets.active >= index) as usize);
            }
            return;
        }
        self.carets.selections.push(Selection::caret(at));
        self.carets.active = self.carets.selections.len() - 1;
        self.merge_overlapping_carets();
    }

    pub fn add_caret_vertically(&mut self, direction: VerticalDirection) {
        let delta = match direction {
            VerticalDirection::Up => -1,
            VerticalDirection::Down => 1,
        };
        let head = self.primary().head;
        let (line, col) =
            crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(head);
        let row = self.viewport.fold_view.step_rows(line as u32, delta) as usize;
        if row == line {
            return;
        }
        self.toggle_caret(
            crate::host::edit::buffer::TextBufferOps(&self.buffer).coords_to_char(row, col),
        );
    }

    pub fn collapse_carets(&mut self) {
        let keep = self.primary();
        self.carets.selections = vec![keep];
        self.carets.active = 0;
    }

    pub(crate) fn collapse(&mut self) -> (bool, Option<RegisterValue>) {
        self.collapse_carets();
        (false, None)
    }

    pub(crate) fn add_caret(
        &mut self,
        direction: VerticalDirection,
    ) -> (bool, Option<RegisterValue>) {
        self.add_caret_vertically(direction);
        (false, None)
    }
}
