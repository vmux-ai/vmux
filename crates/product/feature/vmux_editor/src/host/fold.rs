use std::collections::HashSet;

use crate::rope::{LineCount, LineSlice, Rope};
use vmux_contract::event::FoldGutter;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldRegion {
    pub start: u32,
    pub end: u32,
}

struct IndentWidth(Option<usize>);

impl From<&str> for IndentWidth {
    fn from(line: &str) -> Self {
        let mut width = 0;
        for character in line.chars() {
            match character {
                ' ' => width += 1,
                '\t' => width += 4,
                _ => return Self(Some(width)),
            }
        }
        Self(None)
    }
}

#[derive(bevy_ecs::prelude::Component, Default, Clone, Debug)]
pub struct FoldState {
    pub regions: Vec<FoldRegion>,
    pub collapsed: HashSet<u32>,
}

#[derive(Clone, Copy)]
pub struct FoldIndent<'a>(pub &'a Rope);

impl From<FoldIndent<'_>> for Vec<FoldRegion> {
    fn from(indent: FoldIndent<'_>) -> Self {
        let total = LineCount::from(indent.0).0;
        let mut indents = Vec::with_capacity(total);
        for line in 0..total {
            let text: String = LineSlice::from((indent.0, line))
                .0
                .into_iter()
                .filter(|character| *character != '\n' && *character != '\r')
                .collect();
            indents.push(IndentWidth::from(text.as_str()).0);
        }
        let mut regions = Vec::new();
        for line in 0..total {
            let Some(indent) = indents[line] else {
                continue;
            };
            let mut next = line + 1;
            let mut last = line;
            while next < total {
                match indents[next] {
                    None => next += 1,
                    Some(next_indent) if next_indent > indent => {
                        last = next;
                        next += 1;
                    }
                    Some(_) => break,
                }
            }
            if last > line {
                regions.push(FoldRegion {
                    start: line as u32,
                    end: last as u32,
                });
            }
        }
        regions
    }
}

pub struct FoldIndentLevel(pub u16);

impl From<(&Rope, u16, usize)> for FoldIndentLevel {
    fn from((rope, columns, line): (&Rope, u16, usize)) -> Self {
        let columns = usize::from(columns).max(1);
        let total = LineCount::from(rope).0;
        let mut probe = line;
        while probe < total {
            let text: String = LineSlice::from((rope, probe))
                .0
                .into_iter()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            if let Some(width) = IndentWidth::from(text.as_str()).0 {
                return Self(u16::try_from(width / columns).unwrap_or(u16::MAX));
            }
            probe += 1;
        }
        Self(0)
    }
}

pub struct StickyFoldHeaders(pub Vec<u32>);

impl From<(&FoldState, u32, usize)> for StickyFoldHeaders {
    fn from((state, line, depth): (&FoldState, u32, usize)) -> Self {
        let mut headers = Vec::new();
        for region in &state.regions {
            if line > region.start && line <= region.end && !state.collapsed.contains(&region.start)
            {
                headers.push(region.start);
            }
        }
        headers.sort_unstable();
        headers.dedup();
        if headers.len() > depth {
            headers.drain(..headers.len() - depth);
        }
        Self(headers)
    }
}

pub struct LineFoldGutter(pub FoldGutter);

impl From<(&FoldState, u32)> for LineFoldGutter {
    fn from((state, line): (&FoldState, u32)) -> Self {
        Self(match state.regions.iter().any(|r| r.start == line) {
            true if state.collapsed.contains(&line) => FoldGutter::Collapsed,
            true => FoldGutter::Open,
            false => FoldGutter::None,
        })
    }
}

pub struct HidingFoldHeader(pub Option<u32>);

impl From<(&FoldState, u32)> for HidingFoldHeader {
    fn from((state, line): (&FoldState, u32)) -> Self {
        Self(
            state
                .regions
                .iter()
                .filter(|r| state.collapsed.contains(&r.start) && line > r.start && line <= r.end)
                .min_by_key(|r| r.end - r.start)
                .map(|r| r.start),
        )
    }
}

impl From<(&FoldState, u32)> for FoldView {
    fn from((state, total): (&FoldState, u32)) -> Self {
        let mut spans: Vec<(u32, u32)> = state
            .collapsed
            .iter()
            .filter_map(|s| state.regions.iter().copied().find(|r| r.start == *s))
            .map(|r| (r.start + 1, r.end.min(total.saturating_sub(1))))
            .filter(|(a, b)| a <= b)
            .collect();
        spans.sort_unstable();
        let mut hidden: Vec<(u32, u32)> = Vec::new();
        for (a, b) in spans {
            match hidden.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => hidden.push((a, b)),
            }
        }
        Self { hidden, total }
    }
}

pub struct FoldReconciled;

impl From<&mut FoldState> for FoldReconciled {
    fn from(state: &mut FoldState) -> Self {
        let starts: HashSet<u32> = state.regions.iter().map(|r| r.start).collect();
        state.collapsed.retain(|s| starts.contains(s));
        Self
    }
}

pub struct FoldRegionsUpdated;

impl From<(&mut FoldState, Vec<FoldRegion>)> for FoldRegionsUpdated {
    fn from((state, regions): (&mut FoldState, Vec<FoldRegion>)) -> Self {
        state.regions = regions;
        let _ = FoldReconciled::from(state);
        Self
    }
}

impl From<(&mut FoldState, &Rope)> for FoldRegionsUpdated {
    fn from((state, rope): (&mut FoldState, &Rope)) -> Self {
        Self::from((state, Vec::from(FoldIndent(rope))))
    }
}

pub struct FoldToggled;

impl From<(&mut FoldState, u32)> for FoldToggled {
    fn from((state, line): (&mut FoldState, u32)) -> Self {
        if let Some(r) = state
            .regions
            .iter()
            .copied()
            .filter(|r| line >= r.start && line <= r.end)
            .min_by_key(|r| r.end - r.start)
            && !state.collapsed.remove(&r.start)
        {
            state.collapsed.insert(r.start);
        }
        Self
    }
}

pub struct FoldHeaderToggled;

impl From<(&mut FoldState, u32)> for FoldHeaderToggled {
    fn from((state, start): (&mut FoldState, u32)) -> Self {
        if state.regions.iter().any(|r| r.start == start) && !state.collapsed.remove(&start) {
            state.collapsed.insert(start);
        }
        Self
    }
}

pub struct FoldOpened;

impl From<(&mut FoldState, u32)> for FoldOpened {
    fn from((state, line): (&mut FoldState, u32)) -> Self {
        if let Some(r) = state
            .regions
            .iter()
            .copied()
            .filter(|r| line >= r.start && line <= r.end)
            .min_by_key(|r| r.end - r.start)
        {
            state.collapsed.remove(&r.start);
        }
        Self
    }
}

pub struct FoldClosed;

impl From<(&mut FoldState, u32)> for FoldClosed {
    fn from((state, line): (&mut FoldState, u32)) -> Self {
        if let Some(r) = state
            .regions
            .iter()
            .copied()
            .filter(|r| line >= r.start && line <= r.end)
            .min_by_key(|r| r.end - r.start)
        {
            state.collapsed.insert(r.start);
        }
        Self
    }
}

pub struct FoldRecursiveToggled;

impl From<(&mut FoldState, u32)> for FoldRecursiveToggled {
    fn from((state, line): (&mut FoldState, u32)) -> Self {
        let Some(top) = state
            .regions
            .iter()
            .copied()
            .filter(|r| line >= r.start && line <= r.end)
            .min_by_key(|r| r.end - r.start)
        else {
            return Self;
        };
        let want_collapse = !state.collapsed.contains(&top.start);
        let inner: Vec<u32> = state
            .regions
            .iter()
            .filter(|r| {
                r.start >= top.start && r.start <= top.end && r.end >= top.start && r.end <= top.end
            })
            .map(|r| r.start)
            .collect();
        for s in inner {
            if want_collapse {
                state.collapsed.insert(s);
            } else {
                state.collapsed.remove(&s);
            }
        }
        Self
    }
}

pub struct FoldRevealed;

impl From<(&mut FoldState, u32)> for FoldRevealed {
    fn from((state, line): (&mut FoldState, u32)) -> Self {
        let open: Vec<u32> = state
            .collapsed
            .iter()
            .copied()
            .filter(|s| {
                state
                    .regions
                    .iter()
                    .find(|r| r.start == *s)
                    .is_some_and(|r| line > r.start && line <= r.end)
            })
            .collect();
        for s in open {
            state.collapsed.remove(&s);
        }
        Self
    }
}

pub struct FoldShifted;

impl From<(&mut FoldState, u32, i64)> for FoldShifted {
    fn from((state, at_line, delta): (&mut FoldState, u32, i64)) -> Self {
        if delta == 0 {
            return Self;
        }
        state.collapsed = state
            .collapsed
            .iter()
            .map(|&s| {
                if s >= at_line {
                    (s as i64 + delta).max(0) as u32
                } else {
                    s
                }
            })
            .collect();
        Self
    }
}

#[derive(Default, Clone, Debug)]
pub struct FoldView {
    hidden: Vec<(u32, u32)>,
    total: u32,
}

pub(crate) struct BufferLine(pub(crate) u32);

impl From<(&FoldView, u32)> for BufferLine {
    fn from((view, row): (&FoldView, u32)) -> Self {
        if view.total == 0 {
            return Self(0);
        }
        let mut line = row;
        for &(a, b) in &view.hidden {
            if a <= line {
                line = line.saturating_add(b - a + 1);
            } else {
                break;
            }
        }
        if line < view.total {
            return Self(line);
        }
        let mut last = view.total - 1;
        while last > 0 && LineHidden::from((view, last)).0 {
            last -= 1;
        }
        Self(last)
    }
}

pub struct LineHidden(pub bool);

impl From<(&FoldView, u32)> for LineHidden {
    fn from((view, line): (&FoldView, u32)) -> Self {
        Self(view.hidden.iter().any(|(a, b)| line >= *a && line <= *b))
    }
}

pub struct FoldRow(pub u32);

impl From<(&FoldView, u32)> for FoldRow {
    fn from((view, line): (&FoldView, u32)) -> Self {
        let mut hidden = 0;
        for (a, b) in &view.hidden {
            if *b < line {
                hidden += b - a + 1;
            } else if *a < line {
                hidden += line - a;
            }
        }
        Self(line - hidden)
    }
}

pub struct VisibleRowCount(pub u32);

impl From<&FoldView> for VisibleRowCount {
    fn from(view: &FoldView) -> Self {
        let hidden: u32 = view.hidden.iter().map(|(a, b)| b - a + 1).sum();
        Self(view.total.saturating_sub(hidden).max(1))
    }
}

pub struct SteppedLine(pub u32);

impl From<(&FoldView, u32, i64)> for SteppedLine {
    fn from((view, line, delta): (&FoldView, u32, i64)) -> Self {
        if view.total == 0 {
            return Self(0);
        }
        let last = view.total - 1;
        let mut l = line as i64;
        let dir = delta.signum();
        let mut steps = delta.abs();
        while steps > 0 {
            let mut n = l + dir;
            while n >= 0 && (n as u32) <= last && LineHidden::from((view, n as u32)).0 {
                n += dir;
            }
            if n < 0 || (n as u32) > last {
                break;
            }
            l = n;
            steps -= 1;
        }
        Self((l.max(0) as u32).min(last))
    }
}

pub struct WindowLines(pub Vec<u32>);

impl From<(&FoldView, u32, u32)> for WindowLines {
    fn from((view, first_row, rows): (&FoldView, u32, u32)) -> Self {
        let mut out = Vec::new();
        let mut count = 0u32;
        let mut l = 0u32;
        while l < view.total && (out.len() as u32) < rows {
            if !LineHidden::from((view, l)).0 {
                if count >= first_row {
                    out.push(l);
                }
                count += 1;
            }
            l += 1;
        }
        Self(out)
    }
}

#[cfg(test)]
mod indent_tests {
    use super::*;

    #[test]
    fn folds_indented_block() {
        let r = Rope::from("fn a() {\n    x;\n    y;\n}\nz;\n");
        let regs = Vec::from(FoldIndent(&r));
        assert!(regs.contains(&FoldRegion { start: 0, end: 2 }));
    }

    #[test]
    fn excludes_trailing_blanks() {
        let r = Rope::from("a:\n  b\n\n\nc\n");
        let regs = Vec::from(FoldIndent(&r));
        assert_eq!(regs, vec![FoldRegion { start: 0, end: 1 }]);
    }

    #[test]
    fn nests_deeper_blocks() {
        let r = Rope::from("a:\n  b:\n    c\n  d\ne\n");
        let regs = Vec::from(FoldIndent(&r));
        assert!(regs.contains(&FoldRegion { start: 0, end: 3 }));
        assert!(regs.contains(&FoldRegion { start: 1, end: 2 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_names_the_enclosing_headers_outermost_first() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((
            &mut s,
            vec![
                FoldRegion { start: 0, end: 20 },
                FoldRegion { start: 4, end: 12 },
                FoldRegion { start: 6, end: 8 },
                FoldRegion { start: 30, end: 40 },
            ],
        ));

        assert_eq!(StickyFoldHeaders::from((&s, 7, 5)).0, vec![0, 4, 6]);
        assert_eq!(
            StickyFoldHeaders::from((&s, 4, 5)).0,
            vec![0],
            "a header is not pinned above itself, it is already the top line"
        );
        assert_eq!(StickyFoldHeaders::from((&s, 25, 5)).0, Vec::<u32>::new());
    }

    #[test]
    fn sticky_keeps_the_innermost_headers_when_nesting_runs_deep() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((
            &mut s,
            vec![
                FoldRegion { start: 0, end: 50 },
                FoldRegion { start: 1, end: 40 },
                FoldRegion { start: 2, end: 30 },
            ],
        ));

        assert_eq!(
            StickyFoldHeaders::from((&s, 10, 2)).0,
            vec![1, 2],
            "the closest scopes are the ones worth the space"
        );
    }

    #[test]
    fn a_collapsed_scope_is_not_pinned() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((&mut s, vec![FoldRegion { start: 0, end: 20 }]));
        let _ = FoldToggled::from((&mut s, 0));

        assert_eq!(StickyFoldHeaders::from((&s, 5, 5)).0, Vec::<u32>::new());
    }

    #[test]
    fn a_guide_counts_indent_levels_and_carries_them_through_a_blank_line() {
        let rope = Rope::from("fn a() {\n    let x = 1;\n\n        deep();\n}\n");

        assert_eq!(FoldIndentLevel::from((&rope, 4, 0)).0, 0);
        assert_eq!(FoldIndentLevel::from((&rope, 4, 1)).0, 1);
        assert_eq!(
            FoldIndentLevel::from((&rope, 4, 2)).0,
            2,
            "a blank line takes the next non-blank line's depth so the guide does not break"
        );
        assert_eq!(FoldIndentLevel::from((&rope, 4, 3)).0, 2);
    }

    #[test]
    fn trailing_blank_lines_have_no_guide_to_carry() {
        let rope = Rope::from("fn a() {\n    x;\n}\n\n\n");

        assert_eq!(FoldIndentLevel::from((&rope, 4, 3)).0, 0);
        assert_eq!(FoldIndentLevel::from((&rope, 4, 4)).0, 0);
    }

    #[test]
    fn a_guide_counts_one_level_per_detected_indent_not_per_four_columns() {
        let rope = Rope::from("a\n  b\n    c\n");

        assert_eq!(
            FoldIndentLevel::from((&rope, 2, 1)).0,
            1,
            "a two-space file still guides its first indent"
        );
        assert_eq!(FoldIndentLevel::from((&rope, 2, 2)).0, 2);
        assert_eq!(
            FoldIndentLevel::from((&rope, 8, 2)).0,
            0,
            "four columns is not yet one eight-wide indent"
        );
    }

    impl FoldState {
        fn sample() -> Self {
            let mut s = Self::default();
            let _ = FoldRegionsUpdated::from((
                &mut s,
                vec![
                    FoldRegion { start: 1, end: 4 },
                    FoldRegion { start: 6, end: 8 },
                ],
            ));
            s
        }
    }

    #[test]
    fn gutter_marks_headers() {
        let mut s = FoldState::sample();
        assert_eq!(LineFoldGutter::from((&s, 1)).0, FoldGutter::Open);
        assert_eq!(LineFoldGutter::from((&s, 2)).0, FoldGutter::None);
        let _ = FoldClosed::from((&mut s, 1));
        assert_eq!(LineFoldGutter::from((&s, 1)).0, FoldGutter::Collapsed);
    }

    #[test]
    fn clicking_a_header_toggles_that_header_not_an_overlapping_region() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((
            &mut s,
            vec![
                FoldRegion { start: 3, end: 9 },
                FoldRegion { start: 4, end: 5 },
            ],
        ));

        let _ = FoldHeaderToggled::from((&mut s, 4));

        assert!(s.collapsed.contains(&4));
        assert!(!s.collapsed.contains(&3));
        assert_eq!(LineFoldGutter::from((&s, 4)).0, FoldGutter::Collapsed);
    }

    #[test]
    fn clicking_a_line_that_starts_no_region_folds_nothing() {
        let mut s = FoldState::sample();
        let _ = FoldHeaderToggled::from((&mut s, 2));
        assert!(s.collapsed.is_empty());
    }

    #[test]
    fn view_hides_body_only() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 1));
        let v = FoldView::from((&s, 10));
        assert!(!LineHidden::from((&v, 1)).0);
        assert!(LineHidden::from((&v, 2)).0 && LineHidden::from((&v, 4)).0);
        assert!(!LineHidden::from((&v, 5)).0);
        assert_eq!(VisibleRowCount::from(&v).0, 10 - 3);
        assert_eq!(FoldRow::from((&v, 5)).0, 5 - 3);
    }

    #[test]
    fn step_rows_skips_hidden() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 1));
        let v = FoldView::from((&s, 10));
        assert_eq!(SteppedLine::from((&v, 1, 1)).0, 5);
        assert_eq!(SteppedLine::from((&v, 5, -1)).0, 1);
    }

    #[test]
    fn window_returns_visible_lines() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 1));
        let v = FoldView::from((&s, 10));
        assert_eq!(WindowLines::from((&v, 0, 4)).0, vec![0, 1, 5, 6]);
    }

    #[test]
    fn toggle_recursive_folds_nested() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((
            &mut s,
            vec![
                FoldRegion { start: 0, end: 9 },
                FoldRegion { start: 2, end: 4 },
            ],
        ));
        let _ = FoldRecursiveToggled::from((&mut s, 0));
        assert!(s.collapsed.contains(&0) && s.collapsed.contains(&2));
        let _ = FoldRecursiveToggled::from((&mut s, 0));
        assert!(s.collapsed.is_empty());
    }

    #[test]
    fn reveal_opens_enclosing() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 1));
        let _ = FoldRevealed::from((&mut s, 3));
        assert!(!s.collapsed.contains(&1));
    }

    #[test]
    fn hiding_header_returns_innermost() {
        let mut s = FoldState::default();
        let _ = FoldRegionsUpdated::from((
            &mut s,
            vec![
                FoldRegion { start: 0, end: 9 },
                FoldRegion { start: 2, end: 5 },
            ],
        ));
        let _ = FoldClosed::from((&mut s, 0));
        let _ = FoldClosed::from((&mut s, 2));
        assert_eq!(HidingFoldHeader::from((&s, 3)).0, Some(2));
        assert_eq!(HidingFoldHeader::from((&s, 7)).0, Some(0));
        assert_eq!(HidingFoldHeader::from((&s, 0)).0, None);
    }

    #[test]
    fn shift_moves_collapsed_starts() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 6));
        let _ = FoldShifted::from((&mut s, 2, 3));
        assert!(s.collapsed.contains(&9));
    }

    #[test]
    fn reconcile_drops_stale() {
        let mut s = FoldState::sample();
        let _ = FoldClosed::from((&mut s, 6));
        let _ = FoldRegionsUpdated::from((&mut s, vec![FoldRegion { start: 1, end: 4 }]));
        assert!(!s.collapsed.contains(&6));
    }
}
