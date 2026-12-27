use std::mem;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
    Res, SystemSet,
};
use vmux_ecs::time::Clock;

pub use cell::{
    ActiveHyperlink, CellFlags, CommandBlock, CommandBlockPhase, DEFAULT_SCROLLBACK_LIMIT,
    DEFAULT_SYNC_TIMEOUT_MS, HyperlinkSpan, MAX_SYNC_BUFFER_BYTES, Osc133Signal, PendingHyperlink,
    ScreenBuffer, TerminalCell, TerminalColor, TerminalCursor, TerminalGrid, TerminalModes,
    TerminalParser, TerminalRow, TerminalSize,
};

use osc::{CommandTextFill, FlushActiveHyperlink};
use performer::{FeedStream, TerminalPerformer};
use reflow::ReflowResize;

mod buffer;
mod cell;
mod csi;
mod erase;
mod osc;
mod performer;
mod reflow;
mod sgr;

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
                    (ingest_bytes, materialize_osc)
                        .chain()
                        .in_set(TerminalGridSet::Ingest),
                    resize_grids.in_set(TerminalGridSet::Resize),
                    (flush_sync_output, materialize_osc)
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
    let now = clock.now();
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
    let now = clock.now();
    for (terminal, mut grid, mut parser, mut modes) in &mut terminals {
        if !modes.sync_output_2026 {
            continue;
        }
        let Some(started) = grid.sync_started_at else {
            continue;
        };
        if clock.elapsed_since(started) < Duration::from_millis(grid.sync_timeout_ms) {
            continue;
        }
        modes.sync_output_2026 = false;
        grid.sync_started_at = None;
        let buffered = mem::take(&mut grid.sync_pending_bytes);
        if !buffered.is_empty() {
            let mut performer = TerminalPerformer {
                grid: &mut grid,
                modes: &mut modes,
                now,
            };
            parser.0.advance(&mut performer, &buffered);
        }
        for reply in grid.pending_replies.drain(..) {
            replies.write(TerminalWriteReply {
                terminal,
                bytes: reply,
            });
        }
    }
}
