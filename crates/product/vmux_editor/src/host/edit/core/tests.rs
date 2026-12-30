use std::cmp::Reverse;
use std::path::PathBuf;

use bevy_ecs::prelude::{Entity, World};

use super::super::document::Document;
use super::block::NumberAtCaret;
use super::history::{CheckpointRecorded, HistoryRestored};
use super::marks::JumpPushed;
use super::motion::{MotionStep, NavigationTarget};
use super::ranges::{BlockRows, LineIndent, ResolvedExRange};
use super::search::{NextSearchMatch, SearchMatches, WordUnderCursor};
use super::*;
use crate::edit::command::IsPerCaret;
use crate::edit::motion::{FirstNonBlank, WordPrevTarget};
use crate::edit::register::{RegisterDelete, RegisterYank};
use crate::edit::search::Search;
use crate::edit::text_object::TextObjectSpan;
use crate::edit::undo::{HistoryRedo, HistoryTimeStep, HistoryUndo};
use crate::host::editing::CaretToggled;
use crate::host::editing::document::{
    CaretsCollapsed, CharReplaced, DocumentReshaped, OccurrencesSelected, OverlappingCaretsMerged,
    PutApplied, SubstitutionApplied, VerticalCaretAdded,
};
use crate::keymap::{KeyInput, Mods, vim};

impl EditCoreReadOnlyItem<'_, '_> {
    pub(crate) fn primary(&self) -> Selection {
        PrimarySelection::from(self.carets).0
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn primary(&self) -> Selection {
        PrimarySelection::from(&*self.carets).0
    }

    pub(crate) fn char_at_cell(&self, line: usize, cell: u32) -> usize {
        CellChar::from((&*self.buffer, line, cell)).0
    }

    pub(crate) fn caret_count(&self) -> usize {
        self.carets.selections.len()
    }

    pub(crate) fn cursor_pos(&self) -> CursorPos {
        CaretCursorPos::from((&*self.buffer, self.primary())).0
    }

    pub(crate) fn sel_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        let view = EditCoreReadOnlyItem::from(self);
        let mut out = Vec::new();
        let _ = VisibleSelSpans::from((&view, first, rows, &mut out));
        out
    }

    pub(crate) fn word_highlight_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        let view = EditCoreReadOnlyItem::from(self);
        let mut out = Vec::new();
        let _ = WordHighlightSpans::from((&view, first, rows, &mut out));
        out
    }

    pub(crate) fn search_matches(&self) -> Vec<Range<usize>> {
        SearchMatches::from((&*self.buffer, &*self.search)).0
    }

    pub(crate) fn cached_search_matches(&self) -> &[Range<usize>] {
        match self.search.cache.as_ref() {
            Some((_, _, matches)) => matches.as_slice(),
            None => &[],
        }
    }

    pub(crate) fn search_spans(
        &self,
        matches: &[Range<usize>],
        first: u32,
        rows: u16,
    ) -> Vec<SelSpan> {
        let view = EditCoreReadOnlyItem::from(self);
        let mut out = Vec::new();
        let _ = SearchSpans::from((&view, matches, first, rows, &mut out));
        out
    }

    pub(crate) fn block_rows(&self) -> Vec<Range<usize>> {
        BlockRows::from((&*self.buffer, &*self.carets)).0
    }

    pub(crate) fn mark_saved(&mut self) {
        let _ = DocumentSaved::from(self);
    }

    pub(crate) fn set_caret(&mut self, at: usize) {
        let _ = CaretSet::from((self, at));
    }

    pub(super) fn autoscroll(&self, top: u32, rows: u16) -> Option<u32> {
        if rows == 0 {
            return None;
        }
        let BufferCoords(line, _) = (&*self.buffer, self.primary().head).into();
        let line = line as u32;
        if line < top {
            Some(line)
        } else if line >= top + rows as u32 {
            Some(line + 1 - rows as u32)
        } else {
            None
        }
    }

    fn resolve_motion(&self, from: usize, motion: Motion) -> usize {
        let view = EditCoreReadOnlyItem::from(self);
        MotionStep::from((&view, from, motion)).0
    }

    fn word_prev(&self, from: usize, big: bool) -> usize {
        WordPrevTarget::from((&*self.buffer, from, big)).0
    }

    fn line_indent(&self, line: usize) -> String {
        LineIndent::from((&*self.buffer, line)).0
    }

    fn first_non_blank(&self, from: usize) -> usize {
        FirstNonBlank::from((&*self.buffer, from)).0
    }

    fn search_step(&self, from: usize, reverse: bool) -> Option<usize> {
        let view = EditCoreReadOnlyItem::from(self);
        NextSearchMatch::from((&view, from, reverse)).0
    }

    fn word_under_cursor(&self) -> Option<String> {
        WordUnderCursor::from((&*self.buffer, &*self.carets)).0
    }

    fn ex_range(&self, range: ExRange) -> Range<usize> {
        ResolvedExRange::from((&*self.buffer, &*self.carets, range)).0
    }

    fn number_at_caret(&self) -> Option<(Range<usize>, i64)> {
        NumberAtCaret::from((&*self.buffer, &*self.carets)).0
    }

    fn buf_insert(&mut self, at: usize, text: &str) {
        let _ = BufferInserted::from((self, at, text));
    }

    fn buf_remove(&mut self, range: Range<usize>) {
        let _ = BufferRemoved::from((self, range));
    }

    fn set_active(&mut self, sel: Selection) {
        let _ = ActiveSelectionSet::from((&mut *self.carets, sel));
    }

    fn memory(&mut self) -> &mut CaretMemory {
        let slot = CaretMemoryIndex::from(&mut *self.carets).0;
        &mut self.carets.memory[slot]
    }

    fn place_caret(&mut self, at: usize) {
        let _ = CaretPlaced::from((self, at));
    }

    fn set_head(&mut self, head: usize) {
        let _ = CaretHeadSet::from((self, head));
    }

    fn break_group(&mut self) {
        self.transaction.last_group = None;
    }
}

struct Fixture {
    world: World,
    entity: Entity,
}

impl Fixture {
    fn op(operator: Operator, target: Target) -> EditCommand {
        EditCommand::Op {
            operator,
            target,
            register: None,
        }
    }

    fn put(before: bool) -> EditCommand {
        EditCommand::Put {
            before,
            count: 1,
            register: None,
        }
    }

    fn new(text: &str) -> Self {
        let mut world = World::new();
        let entity = world
            .spawn(Document::from((
                PathBuf::from("a.txt"),
                "Plain Text".into(),
                text,
                EditMode::Insert,
            )))
            .id();
        Self { world, entity }
    }

    fn core(&mut self) -> EditCoreItem<'_, 'static> {
        self.world
            .entity_mut(self.entity)
            .into_components_mut::<EditCore>()
            .unwrap()
    }

    fn multi_caret(text: &str, at: &[usize]) -> Self {
        let mut c_fixture = Fixture::new(text);
        let mut c = c_fixture.core();
        c.set_caret(at[0]);
        for &offset in &at[1..] {
            let _ = CaretToggled::from((&mut c, offset));
        }
        assert_eq!(c.caret_count(), at.len(), "fixture placed every caret");
        c_fixture
    }

    fn block(text: &str, from: (usize, usize), to: (usize, usize)) -> Self {
        let mut c_fixture = Fixture::new(text);
        let mut c = c_fixture.core();
        c.mode.value = EditMode::VisualBlock;
        c.carets.selections = vec![Selection {
            anchor: BufferOffset::from((&c.buffer, BufferCoords(from.0, from.1))).0,
            head: BufferOffset::from((&c.buffer, BufferCoords(to.0, to.1))).0,
        }];
        c_fixture
    }

    fn typed_after_vim_keys(text: &str, caret: usize, keys: &[&str], typed: &str) -> String {
        let mut c_fixture = Fixture::new(text);
        let mut c = c_fixture.core();
        c.mode.value = EditMode::Normal;
        c.set_caret(caret);
        let mut keymap = vim::Fixture::default();
        for key in keys {
            let stroke = KeyInput {
                key: (*key).into(),
                mods: Mods::default(),
                repeat: false,
            };
            for cmd in keymap.handle(&stroke) {
                c.apply(cmd);
            }
        }
        c.apply(EditCommand::InsertText(typed.into()));
        Fixture::text_of(&c)
    }

    fn text_of(c: &EditCoreItem<'_, '_>) -> String {
        c.buffer.rope.to_string()
    }

    fn heads(c: &EditCoreItem<'_, '_>) -> Vec<usize> {
        let mut heads: Vec<usize> = c.carets.selections.iter().map(|s| s.head).collect();
        heads.sort_unstable();
        heads
    }
}

mod editing;
mod motions;
mod operators;

#[cfg(test)]
impl EditCoreItem<'_, '_> {
    pub fn apply(&mut self, cmd: EditCommand) -> EditOutcome {
        if self.carets.selections.len() == 1 {
            self.carets.active = 0;
            return self.apply_at_active(cmd);
        }
        if !IsPerCaret::from(&cmd).0 {
            return self.apply_at_active(cmd);
        }

        let mut order: Vec<usize> = (0..self.carets.selections.len()).collect();
        order.sort_by_key(|&i| Reverse(Range::from(self.carets.selections[i]).start));

        let was_active = self.carets.active;
        let mut outcome = EditOutcome::default();
        self.transaction.in_sweep = true;
        self.transaction.sweep_snapshotted = false;
        for index in order {
            self.carets.active = index;
            let out = self.apply_at_active(cmd.clone());
            outcome.text_changed |= out.text_changed;
            outcome.sel_changed |= out.sel_changed;
            outcome.mode_changed |= out.mode_changed;
            outcome.dirty_changed |= out.dirty_changed;
            outcome.scroll_to = outcome.scroll_to.or(out.scroll_to);
            outcome.yank = outcome.yank.or(out.yank);
        }
        self.transaction.in_sweep = false;
        self.transaction.sweep_snapshotted = false;
        self.carets.active = was_active.min(self.carets.selections.len().saturating_sub(1));
        let _ = OverlappingCaretsMerged::from(&mut *self);
        outcome
    }

    fn apply_at_active(&mut self, cmd: EditCommand) -> EditOutcome {
        let before_sel = self.primary();
        let before_mode = self.mode.value;
        let before_dirty = self.revision.dirty;
        let mut text_changed = false;
        let mut yank: Option<RegisterValue> = None;

        if !matches!(
            &cmd,
            EditCommand::Move(Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown)
                | EditCommand::Select(
                    Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
                )
                | EditCommand::ScrollViewport(_)
        ) {
            self.memory().preferred_vertical_col = None;
        }

        match cmd {
            EditCommand::Move(m) => {
                self.break_group();
                if bool::from(m) {
                    let _ = JumpPushed::from(&mut *self);
                }
                let selection = self.primary();
                let collapse_selection = !matches!(
                    self.mode.value,
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
                ) && selection.anchor != selection.head;
                let h = if collapse_selection {
                    self.memory().preferred_vertical_col = None;
                    let range = Range::from(selection);
                    match Option::<bool>::from(m) {
                        Some(true) => range.start,
                        Some(false) => range.end,
                        None => self.resolve_motion(selection.head, m),
                    }
                } else {
                    NavigationTarget::from((&mut *self, selection.head, m)).0
                };
                if matches!(
                    self.mode.value,
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
                ) {
                    self.set_head(h);
                } else {
                    self.place_caret(h);
                }
            }
            EditCommand::Select(m) => {
                self.break_group();
                let head = self.primary().head;
                let h = NavigationTarget::from((&mut *self, head, m)).0;
                self.set_head(h);
            }
            EditCommand::InsertText(t) => text_changed = self.insert_text(&t),
            EditCommand::OvertypeText(t) => {
                let _ = CheckpointRecorded::from((&mut *self, Group::Insert));
                for ch in t.chars() {
                    let at = self.primary().head;
                    let line_end = self.resolve_motion(at, Motion::LineEnd);
                    if at < line_end {
                        let covered = CharAt::from((&self.buffer.rope, at)).0;
                        self.memory().replaced.push(covered);
                        self.buf_remove(at..at + 1);
                    } else {
                        self.memory().replaced.push(None);
                    }
                    self.buf_insert(at, &ch.to_string());
                    self.set_caret(at + 1);
                }
                text_changed = true;
            }
            EditCommand::ReplaceText(t) => {
                let caret = self.primary().head;
                let next_caret =
                    Self::translated_caret_after_replace(&self.buffer.rope.to_string(), &t, caret);
                let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                self.buffer.rope = Rope::from(t.as_str());
                self.navigation.marks.clear();
                self.set_caret(next_caret);
                text_changed = true;
            }
            EditCommand::InsertTab => text_changed = self.insert_text("\t"),
            EditCommand::InsertNewline => text_changed = self.insert_text("\n"),
            EditCommand::DeleteBack if self.mode.value == EditMode::Replace => {
                let head = self.primary().head;
                if let Some(original) = self.memory().replaced.pop()
                    && head > 0
                {
                    let _ = CheckpointRecorded::from((&mut *self, Group::Delete));
                    self.buf_remove(head - 1..head);
                    if let Some(ch) = original {
                        self.buf_insert(head - 1, &ch.to_string());
                    }
                    self.set_caret(head - 1);
                    text_changed = true;
                }
            }
            EditCommand::DeleteBack => {
                if self.primary().anchor == self.primary().head {
                    let head = self.primary().head;
                    if head > 0 {
                        let _ = CheckpointRecorded::from((&mut *self, Group::Delete));
                        let prev = PrevGrapheme::from((&*self.buffer, head)).0;
                        self.buf_remove(prev..head);
                        self.set_caret(prev);
                        text_changed = true;
                    }
                } else {
                    text_changed = self.delete_selection();
                }
            }
            EditCommand::DeleteForward => {
                if self.primary().anchor != self.primary().head {
                    text_changed = self.delete_selection();
                } else {
                    let head = self.primary().head;
                    if head < CharLen::from(&self.buffer.rope).0 {
                        let _ = CheckpointRecorded::from((&mut *self, Group::Delete));
                        let next = NextGrapheme::from((&*self.buffer, head)).0;
                        self.buf_remove(head..next);
                        text_changed = true;
                    }
                }
            }
            EditCommand::DeleteWordBack => {
                let head = self.primary().head;
                let target = self.word_prev(head, false);
                if target < head {
                    let _ = CheckpointRecorded::from((&mut *self, Group::Delete));
                    self.buf_remove(target..head);
                    self.set_caret(target);
                    text_changed = true;
                }
            }
            EditCommand::Op {
                operator,
                target,
                register,
            } => {
                let outcome = EditOutcome::from((&mut *self, operator, target, register));
                text_changed = outcome.text_changed;
                yank = outcome.yank;
            }
            EditCommand::Put {
                before,
                count,
                register,
            } => text_changed = PutApplied::from((&mut *self, before, count, register)).0,
            EditCommand::ReplaceChar { ch, count } => {
                text_changed = CharReplaced::from((&mut *self, ch, count)).0;
            }
            EditCommand::JoinLines { count, spaces } => {
                for _ in 0..count.max(2) - 1 {
                    let (line, _) = {
                        let BufferCoords(line, col) =
                            BufferCoords::from((&self.buffer, self.primary().head));
                        (line, col)
                    };
                    if line + 1 >= LineCount::from(&self.buffer.rope).0 {
                        break;
                    }
                    let start = LineStart::from((&self.buffer, line)).0;
                    let end = start + LineLength::from((&self.buffer, line)).0;
                    let next = LineStart::from((&self.buffer, line + 1)).0;
                    let next_len = LineLength::from((&self.buffer, line + 1)).0;
                    let mut skip = 0;
                    while skip < next_len {
                        let c = CharAt::from((&self.buffer.rope, next + skip)).0;
                        if matches!(c, Some(' ' | '\t')) {
                            skip += 1;
                        } else {
                            break;
                        }
                    }
                    if !text_changed {
                        let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                    }
                    self.buf_remove(end..next + skip);
                    if spaces
                        && end > start
                        && end < CharLen::from(&self.buffer.rope).0
                        && !matches!(CharAt::from((&self.buffer.rope, end)).0, Some('\n' | ')'))
                        && CharAt::from((&self.buffer.rope, end - 1)).0 != Some(' ')
                    {
                        self.buf_insert(end, " ");
                    }
                    self.set_caret(end);
                    text_changed = true;
                }
            }
            EditCommand::OpenLine { above } => {
                let head = self.primary().head;
                let (line, _) = {
                    let BufferCoords(line, col) = BufferCoords::from((&self.buffer, head));
                    (line, col)
                };
                let indent = self.line_indent(line);
                let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                self.mode.value = EditMode::Insert;
                if above {
                    let at = LineStart::from((&self.buffer, line)).0;
                    self.buf_insert(at, &format!("{indent}\n"));
                    self.set_caret(at + indent.chars().count());
                } else {
                    let at = LineStart::from((&self.buffer, line)).0
                        + LineLength::from((&self.buffer, line)).0;
                    self.buf_insert(at, &format!("\n{indent}"));
                    self.set_caret(at + 1 + indent.chars().count());
                }
                text_changed = true;
            }
            EditCommand::SetMode(m) => {
                self.break_group();
                self.mode.value = m;
                if m == EditMode::Normal {
                    self.set_caret(self.primary().head);
                }
            }
            EditCommand::Undo => {
                if let Some(state) = HistoryUndo::from((
                    &mut *self.history,
                    &self.buffer.rope,
                    self.carets.selections.as_slice(),
                    self.revision.current,
                ))
                .0
                {
                    let _ = HistoryRestored::from((&mut *self, state));
                    text_changed = true;
                }
            }
            EditCommand::Redo => {
                if let Some(state) = HistoryRedo::from((
                    &mut *self.history,
                    &self.buffer.rope,
                    self.carets.selections.as_slice(),
                    self.revision.current,
                ))
                .0
                {
                    let _ = HistoryRestored::from((&mut *self, state));
                    text_changed = true;
                }
            }
            EditCommand::UndoTime { forward, count } => {
                if let Some(state) = HistoryTimeStep::from((
                    &mut *self.history,
                    &self.buffer.rope,
                    self.carets.selections.as_slice(),
                    self.revision.current,
                    forward,
                    count,
                ))
                .0
                {
                    let _ = HistoryRestored::from((&mut *self, state));
                    text_changed = true;
                }
            }
            EditCommand::SetSearch { pattern, forward } => {
                if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
                    self.search.query = Some(search);
                    self.search.highlight = true;
                    let _ = JumpPushed::from(&mut *self);
                    if let Some(at) = self.search_step(self.primary().head, false) {
                        self.set_caret(at);
                    }
                }
            }
            EditCommand::SearchWord { forward } => {
                if let Some(word) = self.word_under_cursor() {
                    let pattern = format!("\\<{}\\>", regex::escape(&word));
                    if let Ok(search) = Search::try_from((pattern.as_str(), forward)) {
                        self.search.query = Some(search);
                        self.search.highlight = true;
                        let _ = JumpPushed::from(&mut *self);
                        if let Some(at) = self.search_step(self.primary().head, false) {
                            self.set_caret(at);
                        }
                    }
                }
            }
            EditCommand::ClearSearchHighlight => self.search.highlight = false,
            EditCommand::OpenFind { .. } | EditCommand::OpenCommandLine => {}
            EditCommand::Substitute {
                range,
                pattern,
                replacement,
                all,
            } => {
                text_changed = SubstitutionApplied::from((
                    &mut *self,
                    range,
                    pattern.as_str(),
                    replacement.as_str(),
                    all,
                ))
                .0
                .0;
            }
            EditCommand::ExDelete(range) => {
                let span = self.ex_range(range);
                if span.start < span.end {
                    let text = RopeSlice::from((&self.buffer.rope, span.clone())).to_string();
                    let _ = RegisterDelete::from((
                        &mut *self.registers,
                        None,
                        RegisterValue {
                            text,
                            kind: RegisterKind::Linewise,
                        },
                    ));
                    let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                    self.buf_remove(span.clone());
                    let at = span.start.min(CharLen::from(&self.buffer.rope).0);
                    self.set_caret(self.first_non_blank(at));
                    text_changed = true;
                }
            }
            EditCommand::ExYank(range) => {
                let span = self.ex_range(range);
                if span.start < span.end {
                    let text = RopeSlice::from((&self.buffer.rope, span)).to_string();
                    let value = RegisterValue {
                        text,
                        kind: RegisterKind::Linewise,
                    };
                    let _ = RegisterYank::from((&mut *self.registers, None, value.clone()));
                    yank = Some(value);
                }
            }
            EditCommand::Reshape(shape) => {
                text_changed = DocumentReshaped::from((&mut *self, shape)).0;
            }
            EditCommand::SetMark(name) => {
                let head = self.primary().head;
                self.navigation.marks.insert(name, head);
            }
            EditCommand::GotoMark { name, linewise } => {
                if let Some(&at) = self.navigation.marks.get(&name) {
                    let at = at.min(CharLen::from(&self.buffer.rope).0);
                    let _ = JumpPushed::from(&mut *self);
                    let target = if linewise {
                        self.first_non_blank(at)
                    } else {
                        at
                    };
                    if matches!(
                        self.mode.value,
                        EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
                    ) {
                        self.set_head(target);
                    } else {
                        self.set_caret(target);
                    }
                }
            }
            EditCommand::JumpList { back, count } => self.jump(back, count),
            EditCommand::ChangeList { back, count } => {
                if !self.navigation.changes.is_empty() {
                    let last = self.navigation.changes.len() - 1;
                    self.navigation.change_index = if back {
                        self.navigation.change_index.saturating_sub(count.max(1))
                    } else {
                        (self.navigation.change_index + count.max(1)).min(last)
                    };
                    let at = self.navigation.changes[self.navigation.change_index.min(last)];
                    self.set_caret(at.min(CharLen::from(&self.buffer.rope).0));
                }
            }
            EditCommand::BeginBlockInsert { after } => {
                let rows = self.block_rows();
                let Some(first) = rows.first().cloned() else {
                    return EditOutcome::default();
                };
                let (line, _) = {
                    let BufferCoords(line, col) = BufferCoords::from((&self.buffer, first.start));
                    (line, col)
                };
                let col = if after {
                    {
                        let BufferCoords(line, col) = BufferCoords::from((&self.buffer, first.end));
                        (line, col)
                    }
                    .1
                } else {
                    {
                        let BufferCoords(line, col) =
                            BufferCoords::from((&self.buffer, first.start));
                        (line, col)
                    }
                    .1
                };
                let lines = (0..rows.len()).map(|i| line + i).collect();
                self.carets.block_insert = Some((lines, col));
                self.mode.value = EditMode::Insert;
                self.set_caret(BufferOffset::from((&self.buffer, BufferCoords(line, col))).0);
            }
            EditCommand::FinishBlockInsert { text } => {
                if let Some((lines, col)) = self.carets.block_insert.take()
                    && !text.is_empty()
                {
                    let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                    for line in lines.into_iter().skip(1).rev() {
                        if line >= LineCount::from(&self.buffer.rope).0 {
                            continue;
                        }
                        let base = LineStart::from((&self.buffer, line)).0;
                        let len = LineLength::from((&self.buffer, line)).0;
                        if col > len {
                            continue;
                        }
                        self.buf_insert(base + col, &text);
                    }
                    text_changed = true;
                }
            }
            EditCommand::Increment(delta) => {
                if let Some((span, value)) = self.number_at_caret() {
                    let width = span.end - span.start;
                    let digits = RopeSlice::from((&self.buffer.rope, span.clone())).to_string();
                    let padded = digits.starts_with('0') && digits.len() > 1;
                    let next = value.saturating_add(delta);
                    let text = if padded {
                        format!("{:0>width$}", next, width = width)
                    } else {
                        next.to_string()
                    };
                    let _ = CheckpointRecorded::from((&mut *self, Group::Other));
                    self.buf_remove(span.clone());
                    self.buf_insert(span.start, &text);
                    self.set_caret(span.start + text.chars().count() - 1);
                    text_changed = true;
                }
            }
            EditCommand::SwapSelectionEnds => {
                let sel = self.primary();
                self.set_active(Selection {
                    anchor: sel.head,
                    head: sel.anchor,
                });
            }
            EditCommand::SelectTextObject(obj) => {
                if let Some(r) = TextObjectSpan::from((obj, &*self.buffer, self.primary().head)).0
                    && r.start < r.end
                {
                    self.set_active(Selection {
                        anchor: r.start,
                        head: PrevGrapheme::from((&*self.buffer, r.end)).0,
                    });
                }
            }
            EditCommand::Save
            | EditCommand::Paste
            | EditCommand::ScrollViewport(_)
            | EditCommand::ScrollCursorTo(_)
            | EditCommand::GotoDefinition
            | EditCommand::FindReferences
            | EditCommand::BeginRename
            | EditCommand::Hover
            | EditCommand::TriggerCompletion
            | EditCommand::FoldToggle
            | EditCommand::FoldOpen
            | EditCommand::FoldClose
            | EditCommand::FoldToggleRecursive
            | EditCommand::FoldAll
            | EditCommand::UnfoldAll => {}
            EditCommand::SelectAllOccurrences => {
                let _ = OccurrencesSelected::from(&mut *self);
            }
            EditCommand::CollapseCarets => {
                let _ = CaretsCollapsed::from(&mut *self);
            }
            EditCommand::AddCaretVertically(direction) => {
                let _ = VerticalCaretAdded::from((&mut *self, direction));
            }
        }

        EditOutcome {
            text_changed,
            sel_changed: self.primary() != before_sel,
            mode_changed: self.mode.value != before_mode,
            dirty_changed: self.revision.dirty != before_dirty,
            scroll_to: None,
            yank,
        }
    }
}
