use super::markdown::{CaretStyle, HeadingStyle};
use super::note_text::{NoteCellPosition, NoteRenderedPosition};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::rc::Rc;
use vmux_contract::event::{FileNoteEditDismissRequest, NoteBlockKind};
use vmux_git::event::GitLineStatus;

use dioxus::html::geometry::{ClientPoint, ElementPoint};
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_contract::event::{FileNoteEditRequest, NoteBlock};
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;
use vmux_ui::scroll::ScrollIntoView;
use vmux_ui::text_run::TextRun;

pub(super) use block::NoteBlockView;
pub(super) use properties::NoteProperties;

use super::EditorFocus;
use super::markdown::{NoteLineChunk, NoteSourceLine};
use super::state::FileUi;
use crate::event::DocumentPointerInput;

mod block;
mod inline;
mod properties;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct NoteCursor {
    pub(super) active: Memo<Option<u32>>,
    editing: Memo<bool>,
    edit_line: Memo<Option<u32>>,
    revision: Memo<u64>,
    generation: u64,
    mounted: Signal<BTreeMap<usize, Rc<MountedData>>>,
}

impl NoteCursor {
    fn place_rendered(
        self,
        index: usize,
        start: u32,
        source: String,
        at: ClientPoint,
        extend: bool,
    ) {
        let rev = self.generation;
        spawn(async move {
            let Some(offset) = TextRun::in_element(format!("note-block-{index}"))
                .offset_at(at.x, at.y)
                .await
            else {
                return;
            };
            if !self.revision.try_read().is_ok_and(|cur| *cur == rev) {
                return;
            }
            let (line, col) = NoteRenderedPosition(&source, start, offset).into();
            self.edit();
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend,
                add: false,
            });
            EditorFocus::FILE.request();
        });
    }

    pub(super) fn new(
        active: Memo<Option<u32>>,
        editing: Memo<bool>,
        edit_line: Memo<Option<u32>>,
    ) -> Self {
        let revision = FileUi::current().use_revision();
        Self {
            active,
            editing,
            edit_line,
            revision,
            generation: revision(),
            mounted: use_signal(BTreeMap::new),
        }
    }

    fn mounted(mut self, index: usize, element: Rc<MountedData>) {
        self.mounted.write().insert(index, element);
    }

    fn unmounted(mut self, index: usize) {
        if let Ok(mut elements) = self.mounted.try_write() {
            elements.remove(&index);
        }
    }

    pub(super) fn editing(self) -> bool {
        (self.editing)()
    }

    pub(super) fn edit_line(self) -> Option<u32> {
        (self.edit_line)()
    }

    pub(super) fn reset(self) {
        let _ = send(&FileNoteEditDismissRequest);
    }

    pub(super) fn set_editing(self, editing: bool) {
        if editing {
            let _ = send(&FileNoteEditRequest);
        } else {
            let _ = send(&FileNoteEditDismissRequest);
        }
    }

    pub(super) fn activate(self, _block_index: usize, _line: u32) {
        self.edit();
        spawn(async move {
            Platform::sleep(0).await;
            EditorFocus::FILE.request();
        });
    }

    pub(super) fn activate_centered(self, block_index: usize, line: u32) {
        self.edit();
        spawn(async move {
            Platform::sleep(0).await;
            EditorFocus::FILE.request();
            let anchors = [
                CaretStyle::ID.to_string(),
                format!("note-line-{line}"),
                format!("note-live-block-{block_index}"),
                format!("note-block-{block_index}"),
            ];
            ScrollIntoView::first_rendered_centered(&anchors.each_ref().map(String::as_str));
        });
    }

    pub(super) fn reveal(self, block_index: usize, line: u32) {
        let anchors = [
            CaretStyle::ID.to_string(),
            format!("note-line-{line}"),
            format!("note-live-block-{block_index}"),
            format!("note-block-{block_index}"),
        ];
        ScrollIntoView::first_rendered(&anchors.each_ref().map(String::as_str));
    }

    fn edit(self) {
        let _ = send(&FileNoteEditRequest);
    }

    pub(super) fn block_index_for_line(blocks: &[NoteBlock], line: u32) -> Option<usize> {
        blocks
            .iter()
            .position(|block| block.start_line <= line && line < block.end_line)
            .or_else(|| blocks.iter().rposition(|block| block.start_line <= line))
            .or_else(|| (!blocks.is_empty()).then_some(0))
    }
}

pub(super) struct NearestBlockPlacement {
    pub(super) cursor: NoteCursor,
    pub(super) blocks: Vec<NoteBlock>,
    pub(super) at: ClientPoint,
    pub(super) extend: bool,
}

impl From<NearestBlockPlacement> for () {
    fn from(placement: NearestBlockPlacement) -> Self {
        let cursor = placement.cursor;
        let blocks = placement.blocks;
        let at = placement.at;
        let extend = placement.extend;
        let rev = cursor.generation;
        spawn(async move {
            let elements = cursor
                .mounted
                .peek()
                .iter()
                .map(|(index, element)| (*index, Rc::clone(element)))
                .collect::<Vec<_>>();
            let mut low = 0;
            let mut high = elements.len();
            let mut nearest = None;
            let mut distance = f64::INFINITY;
            while low < high {
                let middle = (low + high) / 2;
                let (index, element) = &elements[middle];
                let Ok(rect) = element.get_client_rect().await else {
                    break;
                };
                let top = rect.origin.y;
                let bottom = top + rect.size.height;
                let delta = (top - at.y).max(at.y - bottom).max(0.0);
                if delta < distance {
                    distance = delta;
                    nearest = Some((*index, rect));
                }
                if at.y < top {
                    high = middle;
                } else if at.y > bottom {
                    low = middle + 1;
                } else {
                    break;
                }
            }
            if !cursor.revision.try_read().is_ok_and(|cur| *cur == rev) {
                return;
            }
            let Some((index, rect)) = nearest else {
                return;
            };
            let Some(block) = blocks.get(index) else {
                return;
            };
            let point = ClientPoint::new(
                at.x.clamp(rect.origin.x, rect.origin.x + rect.size.width.max(1.0)),
                at.y.clamp(rect.origin.y, rect.origin.y + rect.size.height.max(1.0)),
            );
            if cursor.editing() && (cursor.active)() == Some(index as u32) {
                cursor.edit();
                cursor.place_block(index, block.start_line, block.source.clone(), point);
            } else {
                cursor.place_rendered(index, block.start_line, block.source.clone(), point, extend);
            }
        });
    }
}

pub(super) struct BlankLineSlot(pub(super) Option<usize>);

impl From<(&[NoteBlock], u32)> for BlankLineSlot {
    fn from((blocks, line): (&[NoteBlock], u32)) -> Self {
        if blocks
            .iter()
            .any(|block| block.start_line <= line && line < block.end_line)
        {
            return Self(None);
        }
        Self(Some(
            blocks
                .iter()
                .position(|block| line < block.start_line)
                .unwrap_or(blocks.len()),
        ))
    }
}

#[component]
pub(super) fn NoteBlankLine(line: u32, col: u32, keymap: KeymapKind) -> Element {
    let text = " ".repeat(col as usize);
    let chunks = NoteLineChunk::split(&text, Some(col), None);
    let caret_width_class = CaretStyle(keymap).width();
    rsx! {
        div {
            id: "note-line-{line}",
            "data-note-edit-line": "{line}",
            class: "my-3 min-h-[1lh] w-full whitespace-pre-wrap break-words",
            NoteSourceLine {
                chunks,
                caret_width_class: caret_width_class.to_string(),
            }
        }
    }
}

struct NoteSourcePlacement(NoteCursor);

impl NoteSourcePlacement {
    fn place(
        self,
        element_id: String,
        line: u32,
        source: String,
        prefix: u32,
        at: ClientPoint,
        extend: bool,
    ) {
        let document_revision = self.0.generation;
        let revision = self.0.revision;
        spawn(async move {
            let Some(offset) = TextRun::in_element(element_id).offset_at(at.x, at.y).await else {
                return;
            };
            if !revision
                .try_read()
                .is_ok_and(|current| *current == document_revision)
            {
                return;
            }
            let (_, col) = NoteCellPosition(&source, line, prefix + offset).into();
            let _ = send(&DocumentPointerInput {
                revision: document_revision,
                line,
                col,
                extend,
                add: false,
            });
            EditorFocus::FILE.request();
        });
    }
}

impl NoteCursor {
    fn place_list(self, line: u32, source: String, at: ClientPoint) {
        let rev = self.generation;
        spawn(async move {
            let Some(offset) = TextRun::in_element(format!("note-list-line-{line}"))
                .offset_at(at.x, at.y)
                .await
            else {
                return;
            };
            if !self.revision.try_read().is_ok_and(|cur| *cur == rev) {
                return;
            }
            let (line, col) = NoteRenderedPosition(&source, line, offset).into();
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend: false,
                add: false,
            });
            EditorFocus::FILE.request();
        });
    }
}

impl NoteCursor {
    fn place_block(self, index: usize, start_line: u32, source: String, at: ClientPoint) {
        let rev = self.generation;
        spawn(async move {
            let Some(offset) = TextRun::in_element(format!("note-live-block-{index}"))
                .offset_at(at.x, at.y)
                .await
            else {
                return;
            };
            if !self.revision.try_read().is_ok_and(|cur| *cur == rev) {
                return;
            }
            let (line, col) = NoteCellPosition(&source, start_line, offset).into();
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend: false,
                add: false,
            });
            EditorFocus::FILE.request();
        });
    }
}

#[derive(Clone, PartialEq)]
struct NoteSourceChunk {
    text: String,
    selected: bool,
    caret_before: bool,
}

impl NoteSourceChunk {
    fn note_pointer_line(
        at: ElementPoint,
        height: f64,
        start: u32,
        end: u32,
        block: &NoteBlockKind,
        list_hit: Option<u32>,
    ) -> u32 {
        if matches!(block, NoteBlockKind::List { .. })
            && let Some(line) = list_hit
        {
            return line;
        }
        let count = end.saturating_sub(start).max(1);
        if height <= 0.0 {
            return start;
        }
        let ratio = (at.y / height).clamp(0.0, 1.0);
        start + ((ratio * count as f64).floor() as u32).min(count - 1)
    }

    fn note_edit_block_class(block: &NoteBlockKind) -> &'static str {
        match block {
            NoteBlockKind::Heading { level, .. } => HeadingStyle(*level).class(),
            NoteBlockKind::Paragraph { .. } => "my-3.5",
            NoteBlockKind::List { .. } => "my-3.5 pl-6",
            NoteBlockKind::CodeBlock { .. } => {
                "my-5 rounded-xl border border-border/70 bg-card/80 px-4 py-3.5 font-mono text-[13px] leading-[1.6]"
            }
            NoteBlockKind::BlockQuote { .. } => {
                "my-5 border-l-2 border-foreground/25 py-0.5 pl-4 text-foreground/70 italic"
            }
            NoteBlockKind::Table { .. } => {
                "my-5 rounded-xl border border-border/70 bg-card/45 p-3 font-mono text-xs"
            }
            NoteBlockKind::ThematicBreak => "my-8",
            NoteBlockKind::Html { .. } => "my-3.5 whitespace-pre-wrap text-foreground/60",
        }
    }

    fn note_block_diff_marker(
        markers: &HashMap<u32, GitLineStatus>,
        start_line: u32,
        end_line: u32,
    ) -> Option<GitLineStatus> {
        let priority = |marker| match marker {
            GitLineStatus::Staged => 0,
            GitLineStatus::Deleted => 1,
            GitLineStatus::Added => 2,
            GitLineStatus::Modified => 3,
        };
        (start_line..=end_line)
            .filter_map(|line| markers.get(&(line + 1)).copied())
            .max_by_key(|marker| priority(*marker))
    }
}

struct NoteSourceChunks(Vec<NoteSourceChunk>);

impl From<(&[char], u32, u32, u32, &[(u32, u32)])> for NoteSourceChunks {
    fn from(
        (source, start, end, caret, selections): (&[char], u32, u32, u32, &[(u32, u32)]),
    ) -> Self {
        let mut boundaries = vec![start, end];
        if start <= caret && caret < end {
            boundaries.push(caret);
        }
        for (selection_start, selection_end) in selections {
            let clipped_start = (*selection_start).clamp(start, end);
            let clipped_end = (*selection_end).clamp(start, end);
            if clipped_start < clipped_end {
                boundaries.push(clipped_start);
                boundaries.push(clipped_end);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        let mut chunks = Vec::new();
        for range in boundaries.windows(2) {
            let (chunk_start, chunk_end) = (range[0], range[1]);
            chunks.push(NoteSourceChunk {
                text: source[chunk_start as usize..chunk_end as usize]
                    .iter()
                    .map(|character| if *character == '\n' { ' ' } else { *character })
                    .collect(),
                selected: selections.iter().any(|(selection_start, selection_end)| {
                    chunk_start < *selection_end && chunk_end > *selection_start
                }),
                caret_before: caret == chunk_start,
            });
        }
        Self(chunks)
    }
}
