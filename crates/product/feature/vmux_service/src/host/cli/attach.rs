use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Duration;

use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_api::terminal::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermCursor, TermLine,
};
use vmux_transport::service::ServiceConnection;

use crate::platform::{Host, ServicePlatform};

pub(super) struct AttachStdin {
    guard: Option<<Host as ServicePlatform>::RawStdinGuard>,
}

impl AttachStdin {
    pub(super) fn is_tty() -> bool {
        Host::stdin_is_tty()
    }

    pub(super) fn enter() -> Result<Self, String> {
        Ok(Self {
            guard: Some(Host::enter_raw_stdin()?),
        })
    }

    pub(super) async fn read_chunk(&self) -> Option<Vec<u8>> {
        let guard = self.guard.as_ref()?;
        Host::read_raw_stdin(guard).await
    }
}

impl Drop for AttachStdin {
    fn drop(&mut self) {
        self.guard.take();
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(b"\x1b[0m\x1b[?25h");
        let _ = stdout.flush();
    }
}

pub(super) struct AttachSession {
    pub(super) profile: Option<String>,
    pub(super) process_id: ProcessId,
}

impl AttachSession {
    pub(super) async fn run(self) -> Result<(), String> {
        let stdin = AttachStdin::enter()?;
        let conn = std::sync::Arc::new(
            tokio::time::timeout(
                Duration::from_secs(15),
                ServiceConnection::connect_for_profile(self.profile.as_deref()),
            )
            .await
            .map_err(|_| "timed out connecting to vmux_service".to_string())?
            .map_err(|e| format!("cannot connect to vmux_service: {e}"))?,
        );
        let process_id = self.process_id;
        for message in [
            ClientMessage::AttachProcess { process_id },
            ClientMessage::SubscribeProcessOutput {
                process_id,
                enabled: true,
            },
            ClientMessage::RequestSnapshot { process_id },
        ] {
            conn.send(&message)
                .await
                .map_err(|e| format!("cannot attach session: {e}"))?;
        }
        let (msg_tx, mut msg_rx) = tokio::sync::mpsc::unbounded_channel();
        let recv_conn = std::sync::Arc::clone(&conn);
        let recv_task = tokio::spawn(async move {
            while let Ok(Some(message)) = recv_conn.recv().await {
                if msg_tx.send(message).is_err() {
                    break;
                }
            }
        });
        let mut filter = AttachInputFilter {
            prefix_pending: false,
        };
        loop {
            tokio::select! {
                incoming = msg_rx.recv() => match incoming {
                    Some(ServiceMessage::ProcessOutput { process_id: id, data }) if id == process_id => {
                        Self::write_stdout(&data);
                    }
                    Some(ServiceMessage::Snapshot { process_id: id, lines, cursor, .. }) if id == process_id => {
                        let rendered = AttachSnapshotFormat { lines: &lines, cursor: &cursor }.render();
                        Self::write_stdout(rendered.as_bytes());
                    }
                    Some(ServiceMessage::ProcessExited { process_id: id, .. }) if id == process_id => break,
                    None => break,
                    _ => {}
                },
                maybe_bytes = stdin.read_chunk() => {
                    let Some(bytes) = maybe_bytes else { break; };
                    let (forward, detach) = filter.process(&bytes);
                    if !forward.is_empty()
                        && conn.send(&ClientMessage::ProcessInput { process_id, data: forward }).await.is_err()
                    {
                        break;
                    }
                    if detach {
                        let _ = conn.send(&ClientMessage::SubscribeProcessOutput { process_id, enabled: false }).await;
                        let _ = conn.send(&ClientMessage::DetachProcess { process_id }).await;
                        break;
                    }
                }
            }
        }
        recv_task.abort();
        Ok(())
    }

    fn write_stdout(bytes: &[u8]) {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(bytes);
        let _ = stdout.flush();
    }
}

pub(super) struct AttachSnapshotFormat<'a> {
    pub(super) lines: &'a [TermLine],
    pub(super) cursor: &'a TermCursor,
}

impl AttachSnapshotFormat<'_> {
    pub(super) fn render(self) -> String {
        let mut out = String::from("\x1b[2J\x1b[H");
        for (row_idx, line) in self.lines.iter().enumerate() {
            let _ = write!(out, "\x1b[{};1H", row_idx + 1);
            for span in &line.spans {
                Self::write_sgr(&mut out, &span.fg, &span.bg, span.flags);
                out.push_str(&span.text);
            }
            out.push_str("\x1b[0m\x1b[K");
        }
        let vis = if self.cursor.visible {
            "\x1b[?25h"
        } else {
            "\x1b[?25l"
        };
        let _ = write!(
            out,
            "{vis}\x1b[{};{}H",
            self.cursor.row + 1,
            self.cursor.col + 1
        );
        out
    }

    fn write_sgr(out: &mut String, fg: &TermColor, bg: &TermColor, flags: u16) {
        if *fg == TermColor::Default && *bg == TermColor::Default && flags == 0 {
            out.push_str("\x1b[0m");
            return;
        }
        out.push_str("\x1b[0");
        for (bit, code) in [
            (FLAG_BOLD, "1"),
            (FLAG_DIM, "2"),
            (FLAG_ITALIC, "3"),
            (FLAG_UNDERLINE, "4"),
            (FLAG_INVERSE, "7"),
            (FLAG_STRIKETHROUGH, "9"),
        ] {
            if flags & bit != 0 {
                let _ = write!(out, ";{code}");
            }
        }
        match *fg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => {
                let _ = write!(out, ";{}", 30 + i);
            }
            TermColor::Indexed(i) if i < 16 => {
                let _ = write!(out, ";{}", 90 + (i - 8));
            }
            TermColor::Indexed(i) => {
                let _ = write!(out, ";38;5;{i}");
            }
            TermColor::Rgb(r, g, b) => {
                let _ = write!(out, ";38;2;{r};{g};{b}");
            }
        }
        match *bg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => {
                let _ = write!(out, ";{}", 40 + i);
            }
            TermColor::Indexed(i) if i < 16 => {
                let _ = write!(out, ";{}", 100 + (i - 8));
            }
            TermColor::Indexed(i) => {
                let _ = write!(out, ";48;5;{i}");
            }
            TermColor::Rgb(r, g, b) => {
                let _ = write!(out, ";48;2;{r};{g};{b}");
            }
        }
        out.push('m');
    }
}

pub(super) struct AttachInputFilter {
    pub(super) prefix_pending: bool,
}

impl AttachInputFilter {
    pub(super) fn process(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        let mut out = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            if self.prefix_pending {
                self.prefix_pending = false;
                if byte == b'd' {
                    return (out, true);
                }
                out.push(0x02);
                if byte != 0x02 {
                    out.push(byte);
                }
            } else if byte == 0x02 {
                self.prefix_pending = true;
            } else {
                out.push(byte);
            }
        }
        (out, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::terminal::{CursorShape, TermSpan};

    #[test]
    fn attach_snapshot_renders_positioned_rows_and_cursor_without_newlines() {
        let lines = vec![
            TermLine {
                spans: vec![TermSpan {
                    text: "$ ".into(),
                    fg: TermColor::Indexed(2),
                    bg: TermColor::Default,
                    flags: FLAG_BOLD,
                    col: 0,
                    grid_cols: 2,
                    underline_color: None,
                }],
                links: Vec::new(),
            },
            TermLine {
                spans: Vec::new(),
                links: Vec::new(),
            },
        ];
        let cursor = TermCursor {
            col: 2,
            row: 0,
            shape: CursorShape::Block,
            visible: true,
            ch: " ".into(),
        };
        let rendered = AttachSnapshotFormat {
            lines: &lines,
            cursor: &cursor,
        }
        .render();
        assert!(!rendered.contains('\n'));
        assert!(rendered.starts_with("\x1b[2J\x1b[H\x1b[1;1H"));
        assert!(rendered.contains("\x1b[0;1;32m$ "));
        assert!(rendered.ends_with("\x1b[?25h\x1b[1;3H"));
    }

    #[test]
    fn attach_input_filter_detaches_on_ctrl_b_d_without_leaking_prefix() {
        let mut filter = AttachInputFilter {
            prefix_pending: false,
        };
        assert_eq!(filter.process(&[0x02]), (Vec::new(), false));
        assert!(filter.prefix_pending);
        assert_eq!(filter.process(b"d"), (Vec::new(), true));
        assert!(!filter.prefix_pending);

        assert_eq!(filter.process(&[0x02, b'x']), (vec![0x02, b'x'], false));
        assert_eq!(filter.process(&[0x02, 0x02]), (vec![0x02], false));
    }
}
