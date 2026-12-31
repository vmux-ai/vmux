use super::markdown::{CaretStyle, HeadingStyle};
use super::note_text::{NoteCellPosition, NoteRenderedPosition};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::rc::Rc;
use vmux_contract::event::NoteBlockKind;
use vmux_git::event::GitLineStatus;

use dioxus::html::geometry::{ClientPoint, ElementPoint};
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_contract::event::{FileNoteEditRequest, NoteBlock};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;
use vmux_ui::text_run::TextRun;
use vmux_ui::transport::HostEffect;

pub(super) use block::NoteBlockView;
pub(super) use properties::NoteProperties;

use super::EditorFocus;
use super::markdown::{NoteLineChunks, NoteSourceLine};
use super::state::{FileUi, FileUiRevision};
use crate::event::DocumentPointerInput;

mod block;
mod inline;
mod properties;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct NoteCursor {
    pub(super) active: Memo<Option<u32>>,
    pub(super) editing: Memo<bool>,
    pub(super) edit_line: Memo<Option<u32>>,
    pub(super) revision: Memo<u64>,
    pub(super) generation: u64,
    pub(super) mounted: Signal<BTreeMap<usize, Rc<MountedData>>>,
}

pub(super) fn use_note_cursor(
    active: Memo<Option<u32>>,
    editing: Memo<bool>,
    edit_line: Memo<Option<u32>>,
) -> NoteCursor {
    let revision = FileUiRevision::from(FileUi::from(())).0;
    NoteCursor {
        active,
        editing,
        edit_line,
        revision,
        generation: revision(),
        mounted: use_signal(BTreeMap::new),
    }
}

pub(super) struct NoteBlockIndex(pub(super) Option<usize>);

impl From<(&[NoteBlock], u32)> for NoteBlockIndex {
    fn from((blocks, line): (&[NoteBlock], u32)) -> Self {
        Self(
            blocks
                .iter()
                .position(|block| block.start_line <= line && line < block.end_line)
                .or_else(|| blocks.iter().rposition(|block| block.start_line <= line))
                .or_else(|| (!blocks.is_empty()).then_some(0)),
        )
    }
}

pub(super) struct NoteActivate {
    pub(super) block_index: usize,
    pub(super) line: u32,
    pub(super) center: bool,
}

impl From<NoteActivate> for () {
    fn from(activate: NoteActivate) -> Self {
        let _ = send(&FileNoteEditRequest);
        spawn(async move {
            Platform::Sleep(0).await;
            () = <()>::from(FocusClaim::from(EditorFocus::FILE));
            if activate.center {
                let anchors = [
                    CaretStyle::ID.to_string(),
                    format!("note-line-{}", activate.line),
                    format!("note-live-block-{}", activate.block_index),
                    format!("note-block-{}", activate.block_index),
                ];
                let _ = bool::from(HostEffect::RevealFirstRendered {
                    elements: anchors.into(),
                    centered: true,
                });
            }
        });
    }
}

pub(super) struct NoteReveal {
    pub(super) block_index: usize,
    pub(super) line: u32,
}

impl From<NoteReveal> for () {
    fn from(reveal: NoteReveal) -> Self {
        let anchors = [
            CaretStyle::ID.to_string(),
            format!("note-line-{}", reveal.line),
            format!("note-live-block-{}", reveal.block_index),
            format!("note-block-{}", reveal.block_index),
        ];
        let _ = bool::from(HostEffect::RevealFirstRendered {
            elements: anchors.into(),
            centered: false,
        });
    }
}

struct RenderedPlacement {
    cursor: NoteCursor,
    index: usize,
    start: u32,
    source: String,
    at: ClientPoint,
    extend: bool,
}

impl From<RenderedPlacement> for () {
    fn from(placement: RenderedPlacement) -> Self {
        let rev = placement.cursor.generation;
        spawn(async move {
            let Some(offset) = TextRun {
                element_id: format!("note-block-{}", placement.index),
                x: placement.at.x,
                y: placement.at.y,
            }
            .await
            else {
                return;
            };
            if !placement
                .cursor
                .revision
                .try_read()
                .is_ok_and(|cur| *cur == rev)
            {
                return;
            }
            let (line, col) =
                NoteRenderedPosition(&placement.source, placement.start, offset).into();
            let _ = send(&FileNoteEditRequest);
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend: placement.extend,
                add: false,
            });
            () = <()>::from(FocusClaim::from(EditorFocus::FILE));
        });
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
            if (cursor.editing)() && (cursor.active)() == Some(index as u32) {
                let _ = send(&FileNoteEditRequest);
                let () = From::from(BlockPlacement {
                    cursor,
                    index,
                    start_line: block.start_line,
                    source: block.source.clone(),
                    at: point,
                });
            } else {
                let () = From::from(RenderedPlacement {
                    cursor,
                    index,
                    start: block.start_line,
                    source: block.source.clone(),
                    at: point,
                    extend,
                });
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
    let chunks = NoteLineChunks::from((text.as_str(), Some(col), None)).0;
    let caret_width_class = <&str>::from(CaretStyle(keymap));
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

struct SourcePlacement {
    cursor: NoteCursor,
    element_id: String,
    line: u32,
    source: String,
    prefix: u32,
    at: ClientPoint,
    extend: bool,
}

impl From<SourcePlacement> for () {
    fn from(placement: SourcePlacement) -> Self {
        let document_revision = placement.cursor.generation;
        let revision = placement.cursor.revision;
        spawn(async move {
            let Some(offset) = TextRun {
                element_id: placement.element_id,
                x: placement.at.x,
                y: placement.at.y,
            }
            .await
            else {
                return;
            };
            if !revision
                .try_read()
                .is_ok_and(|current| *current == document_revision)
            {
                return;
            }
            let (_, col) =
                NoteCellPosition(&placement.source, placement.line, placement.prefix + offset)
                    .into();
            let _ = send(&DocumentPointerInput {
                revision: document_revision,
                line: placement.line,
                col,
                extend: placement.extend,
                add: false,
            });
            () = <()>::from(FocusClaim::from(EditorFocus::FILE));
        });
    }
}

struct ListPlacement {
    cursor: NoteCursor,
    line: u32,
    source: String,
    at: ClientPoint,
}

impl From<ListPlacement> for () {
    fn from(placement: ListPlacement) -> Self {
        let rev = placement.cursor.generation;
        spawn(async move {
            let Some(offset) = TextRun {
                element_id: format!("note-list-line-{}", placement.line),
                x: placement.at.x,
                y: placement.at.y,
            }
            .await
            else {
                return;
            };
            if !placement
                .cursor
                .revision
                .try_read()
                .is_ok_and(|cur| *cur == rev)
            {
                return;
            }
            let (line, col) =
                NoteRenderedPosition(&placement.source, placement.line, offset).into();
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend: false,
                add: false,
            });
            () = <()>::from(FocusClaim::from(EditorFocus::FILE));
        });
    }
}

struct BlockPlacement {
    cursor: NoteCursor,
    index: usize,
    start_line: u32,
    source: String,
    at: ClientPoint,
}

impl From<BlockPlacement> for () {
    fn from(placement: BlockPlacement) -> Self {
        let rev = placement.cursor.generation;
        spawn(async move {
            let Some(offset) = TextRun {
                element_id: format!("note-live-block-{}", placement.index),
                x: placement.at.x,
                y: placement.at.y,
            }
            .await
            else {
                return;
            };
            if !placement
                .cursor
                .revision
                .try_read()
                .is_ok_and(|cur| *cur == rev)
            {
                return;
            }
            let (line, col) =
                NoteCellPosition(&placement.source, placement.start_line, offset).into();
            let _ = send(&DocumentPointerInput {
                revision: rev,
                line,
                col,
                extend: false,
                add: false,
            });
            () = <()>::from(FocusClaim::from(EditorFocus::FILE));
        });
    }
}

#[derive(Clone, PartialEq)]
struct NoteSourceChunk {
    text: String,
    selected: bool,
    caret_before: bool,
}

struct NotePointerLine(u32);

impl From<(ElementPoint, f64, u32, u32, &NoteBlockKind, Option<u32>)> for NotePointerLine {
    fn from(
        (at, height, start, end, block, list_hit): (
            ElementPoint,
            f64,
            u32,
            u32,
            &NoteBlockKind,
            Option<u32>,
        ),
    ) -> Self {
        if matches!(block, NoteBlockKind::List { .. })
            && let Some(line) = list_hit
        {
            return Self(line);
        }
        let count = end.saturating_sub(start).max(1);
        if height <= 0.0 {
            return Self(start);
        }
        let ratio = (at.y / height).clamp(0.0, 1.0);
        Self(start + ((ratio * count as f64).floor() as u32).min(count - 1))
    }
}

struct NoteEditBlockClass(&'static str);

impl From<&NoteBlockKind> for NoteEditBlockClass {
    fn from(block: &NoteBlockKind) -> Self {
        Self(match block {
            NoteBlockKind::Heading { level, .. } => <&str>::from(HeadingStyle(*level)),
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
        })
    }
}

struct NoteBlockDiffMarker(Option<GitLineStatus>);

impl From<(&HashMap<u32, GitLineStatus>, u32, u32)> for NoteBlockDiffMarker {
    fn from((markers, start_line, end_line): (&HashMap<u32, GitLineStatus>, u32, u32)) -> Self {
        let priority = |marker| match marker {
            GitLineStatus::Staged => 0,
            GitLineStatus::Deleted => 1,
            GitLineStatus::Added => 2,
            GitLineStatus::Modified => 3,
        };
        Self(
            (start_line..=end_line)
                .filter_map(|line| markers.get(&(line + 1)).copied())
                .max_by_key(|marker| priority(*marker)),
        )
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
