use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::{Res, Single};
use bevy_ecs::system::SystemParam;
use vmux_job::JobWake;

use super::TerminalSession;
use super::terminal::{FrameOutput, KeyReader, LiveWriter, RawTerminalGuard};
use crate::tui_render::CockpitInput;

#[derive(SystemParam)]
pub(super) struct TerminalIo<'w, 's> {
    writer: Single<'w, 's, &'static mut LiveWriter>,
    session: Single<'w, 's, &'static mut TerminalSession>,
    wake: Option<Res<'w, JobWake>>,
}

impl TerminalIo<'_, '_> {
    pub(super) fn write_stdout(&mut self, text: &str) {
        self.clear_transient();
        let _ = FrameOutput::from((text, true));
    }

    pub(super) fn write_stderr(&mut self, text: &str) {
        self.clear_transient();
        let _ = FrameOutput::from((text, false));
    }

    pub(super) fn draw_transient(&mut self, block: &str) {
        if self.writer.transient_lines > 0 && block == self.writer.last_transient {
            return;
        }
        let lines = FrameOutput::from((block, self.writer.transient_lines, true))
            .0
            .max(1);
        (self.writer.transient_lines, self.writer.last_transient) = (lines, block.to_owned());
    }

    pub(super) fn clear_transient(&mut self) {
        if self.writer.transient_lines > 0 {
            let _ = FrameOutput::from((self.writer.transient_lines, true));
            (self.writer.transient_lines, self.writer.last_transient) = (0, String::new());
        }
    }

    pub(super) fn start_ticker(&mut self) {
        if let (None, Some(w)) = (&self.writer.ticker_stop, self.wake.as_ref()) {
            self.writer.ticker_stop = Some(Self::spawn_loop(w.0.clone(), false));
        }
    }

    pub(super) fn stop_ticker(&mut self) {
        if let Some(stop) = self.writer.ticker_stop.take() {
            stop.store(true, Ordering::Release);
        }
    }

    pub(super) fn ensure_active(&mut self, alt_screen: bool) -> io::Result<()> {
        if self.session.0.guard.is_some() && self.session.0.alt_screen == alt_screen {
            return Ok(());
        }
        self.deactivate();
        let (s, w) = (&mut self.session.0, self.wake.as_ref());
        (s.guard, s.alt_screen) = (Some(RawTerminalGuard::try_from(alt_screen)?), alt_screen);
        s.poller_stop = w.map(|w| Self::spawn_loop(w.0.clone(), true));
        Ok(())
    }

    pub(super) fn deactivate(&mut self) {
        let s = &mut self.session.0;
        if let Some(stop) = s.poller_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if s.inline_lines > 0 {
            let _ = FrameOutput::from((s.inline_lines, false));
        }
        (s.inline_lines, s.guard, s.reader) = (0, None, KeyReader::default());
        s.last_frame.clear();
    }

    pub(super) fn poll_keys(&mut self) -> io::Result<Vec<CockpitInput>> {
        match self.session.0.guard.is_some() {
            true => Vec::try_from(&mut self.session.0.reader),
            false => Ok(Vec::new()),
        }
    }

    pub(super) fn flush_screen(&mut self, frame: &str) {
        if frame != self.session.0.last_frame {
            let _ = FrameOutput::from(frame);
            self.session.0.last_frame = frame.to_owned();
        }
    }

    pub(super) fn flush_inline(&mut self, card: &str) {
        let s = &mut self.session.0;
        if card != s.last_frame {
            s.inline_lines = FrameOutput::from((card, s.inline_lines, false)).0;
            s.last_frame = card.to_owned();
        }
    }

    fn spawn_loop(wake: Waker, poll_stdin: bool) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let pool = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        pool.spawn(async move {
            while !flag.load(Ordering::Acquire) {
                let ready = poll_stdin && crate::platform::StdinReadyPoll::from(80).0;
                if !poll_stdin {
                    thread::sleep(Duration::from_millis(90));
                }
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
