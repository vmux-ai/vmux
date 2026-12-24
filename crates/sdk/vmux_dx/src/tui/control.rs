use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::ResMut;
use bevy_ecs::system::SystemParam;

use super::TerminalSession;
use super::terminal::{FrameOutput, KeyReader, LiveWriter, RawTerminalGuard};
use crate::tui_render::CockpitInput;

#[derive(SystemParam)]
pub(super) struct TerminalIo<'w> {
    writer: ResMut<'w, LiveWriter>,
    session: ResMut<'w, TerminalSession>,
}

impl TerminalIo<'_> {
    pub(super) fn write_stdout(&mut self, text: &str) {
        self.clear_transient();
        FrameOutput::write_stdout(text);
    }

    pub(super) fn write_stderr(&mut self, text: &str) {
        self.clear_transient();
        FrameOutput::write_stderr(text);
    }

    pub(super) fn draw_transient(&mut self, block: &str) {
        if self.writer.transient_lines > 0 && block == self.writer.last_transient {
            return;
        }
        let count = FrameOutput::write_transient(block, self.writer.transient_lines);
        self.writer.transient_lines = count.max(1);
        self.writer.last_transient = block.to_owned();
    }

    pub(super) fn clear_transient(&mut self) {
        if self.writer.transient_lines == 0 {
            return;
        }
        FrameOutput::clear_transient(self.writer.transient_lines);
        self.writer.transient_lines = 0;
        self.writer.last_transient.clear();
    }

    pub(super) fn start_ticker(&mut self, wake: Waker) {
        if self.writer.ticker_stop.is_none() {
            self.writer.ticker_stop = Some(Self::spawn_loop(wake, false));
        }
    }

    pub(super) fn stop_ticker(&mut self) {
        if let Some(stop) = self.writer.ticker_stop.take() {
            stop.store(true, Ordering::Release);
        }
    }

    pub(super) fn ensure_active(&mut self, alt_screen: bool, wake: Waker) -> io::Result<()> {
        if self.session.0.guard.is_some() && self.session.0.alt_screen == alt_screen {
            return Ok(());
        }
        self.deactivate();
        self.session.0.guard = Some(RawTerminalGuard::new(alt_screen)?);
        self.session.0.alt_screen = alt_screen;
        self.session.0.poller_stop = Some(Self::spawn_loop(wake, true));
        Ok(())
    }

    pub(super) fn deactivate(&mut self) {
        if let Some(stop) = self.session.0.poller_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if self.session.0.inline_lines > 0 {
            FrameOutput::clear_inline(self.session.0.inline_lines);
            self.session.0.inline_lines = 0;
        }
        self.session.0.guard = None;
        self.session.0.last_frame.clear();
        self.session.0.reader = KeyReader::new();
    }

    pub(super) fn poll_keys(&mut self) -> io::Result<Vec<CockpitInput>> {
        if self.session.0.guard.is_none() {
            return Ok(Vec::new());
        }
        self.session.0.reader.drain()
    }

    pub(super) fn flush_screen(&mut self, frame: &str) {
        if frame != self.session.0.last_frame {
            FrameOutput::write_screen(frame);
            self.session.0.last_frame = frame.to_owned();
        }
    }

    pub(super) fn flush_inline(&mut self, card: &str) {
        if card != self.session.0.last_frame {
            self.session.0.inline_lines =
                FrameOutput::write_inline(card, self.session.0.inline_lines);
            self.session.0.last_frame = card.to_owned();
        }
    }

    fn spawn_loop(wake: Waker, poll_stdin: bool) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    let ready = if poll_stdin {
                        crate::platform::StdinReadyPoll::from(80).0
                    } else {
                        thread::sleep(Duration::from_millis(90));
                        false
                    };
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    wake.wake_by_ref();
                    if ready {
                        thread::sleep(Duration::from_millis(8));
                    }
                }
            })
            .detach();
        stop
    }
}
