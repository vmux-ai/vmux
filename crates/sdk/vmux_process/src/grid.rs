use std::mem;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
    Res, SystemSet,
};
use vmux_ecs::time::{Clock, Instant};

pub use cell::{
    ActiveHyperlink, CellFlags, CommandBlock, CommandBlockPhase, DEFAULT_SCROLLBACK_LIMIT,
    DEFAULT_SYNC_TIMEOUT_MS, HyperlinkSpan, MAX_SYNC_BUFFER_BYTES, Osc133Signal, PendingHyperlink,
    ScreenBuffer, TerminalCell, TerminalColor, TerminalCursor, TerminalGrid, TerminalModes,
    TerminalParser, TerminalRow, TerminalSize,
};
pub use keyboard::{
    KITTY_FLAG_DISAMBIGUATE, KITTY_FLAG_REPORT_ALL_KEYS, KITTY_FLAG_REPORT_ALTERNATE,
    KITTY_FLAG_REPORT_EVENTS, KITTY_FLAG_REPORT_TEXT, KITTY_KEYBOARD_MAX_STACK_DEPTH, KittyKey,
    KittyKeyEncoded, KittyKeyEventType, KittyKeyInput, KittyKeyModifiers,
};
pub use media::{
    DEFAULT_INLINE_IMAGE_BUDGET_BYTES, InlineImage, InlineImageAnchor, InlineImageBudget,
    InlineImageFormat, MAX_APC_BUFFER_BYTES, MAX_KITTY_CHUNK_BYTES, PendingImageDelete,
    PendingInlineImage,
};
pub use sixel::{MAX_SIXEL_COLORS, MAX_SIXEL_DIM};

use apc::AdvanceWithApc;
use osc::CommandTextFill;
pub(crate) use osc::FlushActiveHyperlink;
pub(crate) use performer::FeedStream;
pub(crate) use reflow::ReflowResize;

mod apc;
mod buffer;
mod cell;
mod csi;
mod erase;
mod keyboard;
mod media;
mod osc;
mod performer;
mod reflow;
mod sgr;
mod sixel;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalGridSet {
    Ingest,
    Resize,
    FlushSync,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TerminalBytesReceived {
    pub terminal: Entity,
    pub bytes: Vec<u8>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TerminalResizeRequest {
    pub terminal: Entity,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TerminalWriteReply {
    pub terminal: Entity,
    pub bytes: Vec<u8>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CommandBlockCompleted {
    pub terminal: Entity,
    pub block: Entity,
    pub exit_code: Option<i32>,
}

pub struct TerminalGridPlugin;

impl Plugin for TerminalGridPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .add_message::<TerminalBytesReceived>()
            .add_message::<TerminalResizeRequest>()
            .add_message::<TerminalWriteReply>()
            .add_message::<CommandBlockCompleted>()
            .configure_sets(
                Update,
                (
                    TerminalGridSet::Ingest,
                    TerminalGridSet::Resize,
                    TerminalGridSet::FlushSync,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    (ingest_bytes, materialize_osc, materialize_images)
                        .chain()
                        .in_set(TerminalGridSet::Ingest),
                    resize_grids.in_set(TerminalGridSet::Resize),
                    (flush_sync_output, materialize_osc, materialize_images)
                        .chain()
                        .in_set(TerminalGridSet::FlushSync),
                ),
            );
    }
}

fn ingest_bytes(
    mut reader: MessageReader<TerminalBytesReceived>,
    mut terminals: Query<(&mut TerminalGrid, &mut TerminalParser, &mut TerminalModes)>,
    mut replies: MessageWriter<TerminalWriteReply>,
    clock: Res<Clock>,
) {
    let now = Instant::from(&*clock);
    for event in reader.read() {
        let Ok((mut grid, mut parser, mut modes)) = terminals.get_mut(event.terminal) else {
            continue;
        };
        let _ = FeedStream::from((
            &mut *parser,
            &mut *grid,
            &mut *modes,
            now,
            event.bytes.as_slice(),
        ));
        for reply in grid.pending_replies.drain(..) {
            replies.write(TerminalWriteReply {
                terminal: event.terminal,
                bytes: reply,
            });
        }
    }
}

#[derive(Clone, Copy)]
struct ApplyBlockSignal;

impl From<(&TerminalGrid, &mut CommandBlock, Osc133Signal)> for ApplyBlockSignal {
    fn from((grid, block, signal): (&TerminalGrid, &mut CommandBlock, Osc133Signal)) -> Self {
        match signal.phase {
            CommandBlockPhase::Prompt => {}
            CommandBlockPhase::Input => {
                block.command_start_row = signal.row;
                block.command_start_col = signal.col;
                block.phase = CommandBlockPhase::Input;
            }
            CommandBlockPhase::Output => {
                let mut text = String::new();
                let _ = CommandTextFill::from((
                    grid,
                    block.command_start_row,
                    block.command_start_col,
                    signal.row,
                    signal.col,
                    &mut text,
                ));
                block.command_text = text;
                block.output_start_row = Some(signal.row);
                block.phase = CommandBlockPhase::Output;
            }
            CommandBlockPhase::Completed => {
                block.output_end_row = Some(signal.row);
                block.exit_code = signal.exit_code;
                block.phase = CommandBlockPhase::Completed;
            }
        }
        Self
    }
}

fn materialize_osc(
    mut commands: Commands,
    mut terminals: Query<(Entity, &mut TerminalGrid)>,
    mut blocks: Query<&mut CommandBlock>,
    mut completed: MessageWriter<CommandBlockCompleted>,
) {
    for (terminal, mut grid) in &mut terminals {
        let signals = mem::take(&mut grid.pending_osc133);
        let mut staged: Option<(Entity, CommandBlock)> = None;
        for signal in signals {
            match signal.phase {
                CommandBlockPhase::Prompt => {
                    if let Some((prev_id, prev_block)) = staged.take() {
                        commands
                            .entity(prev_id)
                            .insert((ChildOf(terminal), prev_block));
                    }
                    let id = commands.spawn_empty().id();
                    staged = Some((
                        id,
                        CommandBlock {
                            prompt_row: signal.row,
                            command_start_row: signal.row,
                            command_start_col: signal.col,
                            output_start_row: None,
                            output_end_row: None,
                            command_text: String::new(),
                            exit_code: None,
                            phase: CommandBlockPhase::Prompt,
                        },
                    ));
                    grid.active_command_block = Some(id);
                }
                CommandBlockPhase::Input | CommandBlockPhase::Output => {
                    if let Some((staged_id, ref mut block)) = staged
                        && grid.active_command_block == Some(staged_id)
                    {
                        let _ = ApplyBlockSignal::from((&*grid, block, signal));
                    } else if let Some(block_id) = grid.active_command_block
                        && let Ok(mut block) = blocks.get_mut(block_id)
                    {
                        let _ = ApplyBlockSignal::from((&*grid, &mut *block, signal));
                    } else if signal.phase == CommandBlockPhase::Input {
                        let id = commands.spawn_empty().id();
                        staged = Some((
                            id,
                            CommandBlock {
                                prompt_row: signal.row,
                                command_start_row: signal.row,
                                command_start_col: signal.col,
                                output_start_row: None,
                                output_end_row: None,
                                command_text: String::new(),
                                exit_code: None,
                                phase: CommandBlockPhase::Input,
                            },
                        ));
                        grid.active_command_block = Some(id);
                    }
                }
                CommandBlockPhase::Completed => {
                    if let Some(block_id) = grid.active_command_block.take() {
                        if let Some((staged_id, mut block)) = staged.take()
                            && staged_id == block_id
                        {
                            let _ = ApplyBlockSignal::from((&*grid, &mut block, signal));
                            commands
                                .entity(staged_id)
                                .insert((ChildOf(terminal), block));
                        } else if let Ok(mut block) = blocks.get_mut(block_id) {
                            let _ = ApplyBlockSignal::from((&*grid, &mut *block, signal));
                        }
                        completed.write(CommandBlockCompleted {
                            terminal,
                            block: block_id,
                            exit_code: signal.exit_code,
                        });
                    }
                }
            }
        }
        if let Some((id, block)) = staged {
            commands.entity(id).insert((ChildOf(terminal), block));
        }
        for span in grid.pending_hyperlinks.drain(..) {
            commands.spawn((
                ChildOf(terminal),
                HyperlinkSpan {
                    row: span.row,
                    start_col: span.start_col,
                    end_col: span.end_col,
                    url: span.url,
                    id: span.id,
                },
            ));
        }
        grid.pending_titles.clear();
        grid.pending_bells = 0;
        grid.pending_clipboard_writes.clear();
    }
}

fn materialize_images(
    mut commands: Commands,
    mut terminals: Query<(Entity, &mut TerminalGrid, Option<&InlineImageBudget>)>,
    existing_images: Query<(Entity, &ChildOf, &InlineImage)>,
) {
    for (terminal, mut grid, budget_opt) in &mut terminals {
        if grid.pending_images.is_empty() && grid.pending_image_deletes.is_empty() {
            continue;
        }
        let deletes = mem::take(&mut grid.pending_image_deletes);
        let incoming = mem::take(&mut grid.pending_images);
        let budget = budget_opt.map_or(DEFAULT_INLINE_IMAGE_BUDGET_BYTES, |b| b.max_total_bytes);
        let mut live: Vec<(Entity, u64, usize)> = Vec::new();
        for (entity, parent, image) in &existing_images {
            if parent.0 != terminal {
                continue;
            }
            let deleted = deletes.iter().any(|del| {
                image.sequence <= del.before_sequence
                    && (del.image_id.is_none() || del.image_id == Some(image.image_id))
            });
            if deleted {
                commands.entity(entity).despawn();
            } else {
                live.push((entity, image.sequence, image.rgba_bytes.len()));
            }
        }
        let mut total_bytes: usize = live.iter().map(|entry| entry.2).sum();
        let mut staged: Vec<PendingInlineImage> = Vec::new();
        for pending in incoming {
            let deleted = deletes.iter().any(|del| {
                pending.sequence <= del.before_sequence
                    && (del.image_id.is_none() || del.image_id == Some(pending.image_id))
            });
            if deleted {
                continue;
            }
            let size = pending.rgba_bytes.len();
            if size > budget {
                continue;
            }
            while total_bytes.saturating_add(size) > budget {
                let live_min = live
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.1)
                    .map(|(idx, entry)| (idx, entry.1));
                let staged_min = staged
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, img)| img.sequence)
                    .map(|(idx, img)| (idx, img.sequence));
                match (live_min, staged_min) {
                    (Some((l_idx, l_seq)), Some((_, s_seq))) if l_seq <= s_seq => {
                        let (entity, _, bytes) = live.swap_remove(l_idx);
                        commands.entity(entity).despawn();
                        total_bytes = total_bytes.saturating_sub(bytes);
                    }
                    (Some((l_idx, _)), None) => {
                        let (entity, _, bytes) = live.swap_remove(l_idx);
                        commands.entity(entity).despawn();
                        total_bytes = total_bytes.saturating_sub(bytes);
                    }
                    (_, Some((s_idx, _))) => {
                        let removed = staged.remove(s_idx);
                        total_bytes = total_bytes.saturating_sub(removed.rgba_bytes.len());
                    }
                    (None, None) => break,
                }
            }
            total_bytes = total_bytes.saturating_add(size);
            staged.push(pending);
        }
        for image in staged {
            commands.spawn((
                ChildOf(terminal),
                InlineImage {
                    image_id: image.image_id,
                    format: image.format,
                    width: image.width,
                    height: image.height,
                    rgba_bytes: image.rgba_bytes,
                    sequence: image.sequence,
                },
                image.anchor,
            ));
        }
    }
}

fn resize_grids(
    mut reader: MessageReader<TerminalResizeRequest>,
    mut terminals: Query<(&mut TerminalGrid, &mut TerminalSize)>,
) {
    for request in reader.read() {
        let Ok((mut grid, mut size)) = terminals.get_mut(request.terminal) else {
            continue;
        };
        let _ = FlushActiveHyperlink::from(&mut *grid);
        let _ = ReflowResize::from((&mut *grid, request.cols, request.rows));
        size.cols = grid.cols;
        size.rows = grid.rows;
    }
}

fn flush_sync_output(
    mut terminals: Query<(
        Entity,
        &mut TerminalGrid,
        &mut TerminalParser,
        &mut TerminalModes,
    )>,
    mut replies: MessageWriter<TerminalWriteReply>,
    clock: Res<Clock>,
) {
    let now = Instant::from(&*clock);
    for (terminal, mut grid, mut parser, mut modes) in &mut terminals {
        if !modes.sync_output_2026 {
            continue;
        }
        let Some(started) = grid.sync_started_at else {
            continue;
        };
        if &*clock - started < Duration::from_millis(grid.sync_timeout_ms) {
            continue;
        }
        modes.sync_output_2026 = false;
        grid.sync_started_at = None;
        let buffered = mem::take(&mut grid.sync_pending_bytes);
        if !buffered.is_empty() {
            let _ = AdvanceWithApc::from((
                &mut *parser,
                &mut *grid,
                &mut *modes,
                now,
                buffered.as_slice(),
            ));
        }
        for reply in grid.pending_replies.drain(..) {
            replies.write(TerminalWriteReply {
                terminal,
                bytes: reply,
            });
        }
    }
}
