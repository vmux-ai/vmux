use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::ResMut;
use bevy_ecs::system::SystemParam;

use super::TerminalSession;
use super::terminal::{FrameOutput, KeyReader, LiveWriter, RawTerminalGuard};
use crate::platform::{DxPlatform, Host};
use crate::tui_render::CockpitInput;

#[derive(SystemParam)]
pub(super) struct LiveOutput<'w> {
    writer: ResMut<'w, LiveWriter>,
}

impl LiveOutput<'_> {
    pub(super) fn write_block(&mut self, text: &str) {
        self.clear_transient();
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(text.as_bytes());
        let _ = stderr.flush();
    }

    pub(super) fn write_stdout(&mut self, text: &str) {
        self.clear_transient();
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

    pub(super) fn write_stderr(&mut self, text: &str) {
        self.clear_transient();
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(text.as_bytes());
        let _ = stderr.flush();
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
        let mut stderr = io::stderr().lock();
        if self.writer.transient_lines > 1 {
            let _ = write!(stderr, "\x1b[{}A", self.writer.transient_lines - 1);
        }
        let _ = stderr.write_all(b"\r\x1b[J\x1b[?25h");
        let _ = stderr.flush();
        self.writer.transient_lines = 0;
        self.writer.last_transient.clear();
    }

    pub(super) fn start_ticker(&mut self, wake: Waker) {
        if self.writer.ticker_stop.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        self.writer.ticker_stop = Some(stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(90));
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    wake.wake_by_ref();
                }
            })
            .detach();
    }

    pub(super) fn stop_ticker(&mut self) {
        if let Some(stop) = self.writer.ticker_stop.take() {
            stop.store(true, Ordering::Release);
        }
    }
}

#[derive(SystemParam)]
pub(super) struct TerminalControl<'w> {
    session: ResMut<'w, TerminalSession>,
}

impl TerminalControl<'_> {
    pub(super) fn ensure_active(&mut self, alt_screen: bool, wake: Waker) -> io::Result<()> {
        if self.session.0.guard.is_some() && self.session.0.alt_screen == alt_screen {
            return Ok(());
        }
        self.deactivate();
        let guard = RawTerminalGuard::new(alt_screen)?;
        self.session.0.guard = Some(guard);
        self.session.0.alt_screen = alt_screen;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        self.session.0.poller_stop = Some(stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    let ready = Host::poll_stdin_ready(80);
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
        Ok(())
    }

    pub(super) fn deactivate(&mut self) {
        if let Some(stop) = self.session.0.poller_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if self.session.0.inline_lines > 0 {
            let mut stderr = io::stderr().lock();
            let _ = write!(stderr, "\r\x1b[{}A\x1b[J", self.session.0.inline_lines);
            let _ = stderr.flush();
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
        if frame == self.session.0.last_frame {
            return;
        }
        FrameOutput::write_screen(frame);
        self.session.0.last_frame = frame.to_owned();
    }

    pub(super) fn flush_inline(&mut self, card: &str) {
        if card == self.session.0.last_frame {
            return;
        }
        self.session.0.inline_lines = FrameOutput::write_inline(card, self.session.0.inline_lines);
        self.session.0.last_frame = card.to_owned();
    }
}
