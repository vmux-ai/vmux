use std::fmt;
use std::future::{Future, IntoFuture};
use std::io::{self, Write as _};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time;
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_api::terminal::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermCursor, TermLine,
};
use vmux_transport::service::{ServiceConnect, ServiceConnectionRecv, ServiceConnectionSend};

use crate::platform::{EnteredRawStdin, RawStdinGuard, RawStdinRead};

struct AttachStdin {
    guard: Option<RawStdinGuard>,
}

impl TryFrom<()> for AttachStdin {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        Ok(Self {
            guard: Some(EnteredRawStdin::try_from(())?.0),
        })
    }
}

impl Drop for AttachStdin {
    fn drop(&mut self) {
        self.guard.take();
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(b"\x1b[0m\x1b[?25h");
        let _ = stdout.flush();
    }
}

struct StdoutWritten;

impl From<&[u8]> for StdoutWritten {
    fn from(bytes: &[u8]) -> Self {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(bytes);
        let _ = stdout.flush();
        Self
    }
}

pub(super) struct AttachSession {
    pub(super) profile: Option<String>,
    pub(super) process_id: ProcessId,
}

impl IntoFuture for AttachSession {
    type Output = Result<(), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let stdin = AttachStdin::try_from(())?;
            let socket = vmux_profile::ServicePaths::from(self.profile.as_deref()).socket();
            let conn = Arc::new(
                time::timeout(Duration::from_secs(15), ServiceConnect(&socket))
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
                ServiceConnectionSend {
                    connection: &conn,
                    message: &message,
                }
                .await
                .map_err(|e| format!("cannot attach session: {e}"))?;
            }
            let (msg_tx, mut msg_rx) = mpsc::unbounded_channel();
            let recv_conn = Arc::clone(&conn);
            let recv_task = tokio::spawn(async move {
                while let Ok(Some(message)) = ServiceConnectionRecv(&recv_conn).await {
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
                            let _ = StdoutWritten::from(data.as_slice());
                        }
                        Some(ServiceMessage::Snapshot { process_id: id, lines, cursor, .. }) if id == process_id => {
                            let rendered = AttachSnapshotFormat { lines: &lines, cursor: &cursor }.to_string();
                            let _ = StdoutWritten::from(rendered.as_bytes());
                        }
                        Some(ServiceMessage::ProcessExited { process_id: id, .. }) if id == process_id => break,
                        None => break,
                        _ => {}
                    },
                    maybe_bytes = async {
                        let guard = stdin.guard.as_ref()?;
                        RawStdinRead::from(guard).0.await
                    } => {
                        let Some(bytes) = maybe_bytes else { break; };
                        let FilteredAttachInput { forward, detach } =
                            FilteredAttachInput::from((&mut filter, bytes.as_slice()));
                        if !forward.is_empty()
                            && (ServiceConnectionSend {
                                connection: &conn,
                                message: &ClientMessage::ProcessInput { process_id, data: forward },
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                        if detach {
                            let _ = ServiceConnectionSend {
                                connection: &conn,
                                message: &ClientMessage::SubscribeProcessOutput { process_id, enabled: false },
                            }
                            .await;
                            let _ = ServiceConnectionSend {
                                connection: &conn,
                                message: &ClientMessage::DetachProcess { process_id },
                            }
                            .await;
                            break;
                        }
                    }
                }
            }
            recv_task.abort();
            Ok(())
        })
    }
}

struct SgrSequence<'a> {
    fg: &'a TermColor,
    bg: &'a TermColor,
    flags: u16,
}

impl fmt::Display for SgrSequence<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self.fg == TermColor::Default && *self.bg == TermColor::Default && self.flags == 0 {
            return f.write_str("\x1b[0m");
        }
        f.write_str("\x1b[0")?;
        for (bit, code) in [
            (FLAG_BOLD, "1"),
            (FLAG_DIM, "2"),
            (FLAG_ITALIC, "3"),
            (FLAG_UNDERLINE, "4"),
            (FLAG_INVERSE, "7"),
            (FLAG_STRIKETHROUGH, "9"),
        ] {
            if self.flags & bit != 0 {
                write!(f, ";{code}")?;
            }
        }
        match *self.fg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => write!(f, ";{}", 30 + i)?,
            TermColor::Indexed(i) if i < 16 => write!(f, ";{}", 90 + (i - 8))?,
            TermColor::Indexed(i) => write!(f, ";38;5;{i}")?,
            TermColor::Rgb(r, g, b) => write!(f, ";38;2;{r};{g};{b}")?,
        }
        match *self.bg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => write!(f, ";{}", 40 + i)?,
            TermColor::Indexed(i) if i < 16 => write!(f, ";{}", 100 + (i - 8))?,
            TermColor::Indexed(i) => write!(f, ";48;5;{i}")?,
            TermColor::Rgb(r, g, b) => write!(f, ";48;2;{r};{g};{b}")?,
        }
        f.write_str("m")
    }
}

pub(super) struct AttachSnapshotFormat<'a> {
    pub(super) lines: &'a [TermLine],
    pub(super) cursor: &'a TermCursor,
}

impl fmt::Display for AttachSnapshotFormat<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\x1b[2J\x1b[H")?;
        for (row_idx, line) in self.lines.iter().enumerate() {
            write!(f, "\x1b[{};1H", row_idx + 1)?;
            for span in &line.spans {
                write!(
                    f,
                    "{}{}",
                    SgrSequence {
                        fg: &span.fg,
                        bg: &span.bg,
                        flags: span.flags,
                    },
                    span.text
                )?;
            }
            f.write_str("\x1b[0m\x1b[K")?;
        }
        let vis = if self.cursor.visible {
            "\x1b[?25h"
        } else {
            "\x1b[?25l"
        };
        write!(
            f,
            "{vis}\x1b[{};{}H",
            self.cursor.row + 1,
            self.cursor.col + 1
        )
    }
}

pub(super) struct AttachInputFilter {
    pub(super) prefix_pending: bool,
}

struct FilteredAttachInput {
    forward: Vec<u8>,
    detach: bool,
}

impl From<(&mut AttachInputFilter, &[u8])> for FilteredAttachInput {
    fn from((filter, bytes): (&mut AttachInputFilter, &[u8])) -> Self {
        let mut forward = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            if filter.prefix_pending {
                filter.prefix_pending = false;
                if byte == b'd' {
                    return Self {
                        forward,
                        detach: true,
                    };
                }
                forward.push(0x02);
                if byte != 0x02 {
                    forward.push(byte);
                }
            } else if byte == 0x02 {
                filter.prefix_pending = true;
            } else {
                forward.push(byte);
            }
        }
        Self {
            forward,
            detach: false,
        }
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
        .to_string();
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
        let first = FilteredAttachInput::from((&mut filter, [0x02].as_slice()));
        assert_eq!((first.forward, first.detach), (Vec::new(), false));
        assert!(filter.prefix_pending);
        let second = FilteredAttachInput::from((&mut filter, b"d".as_slice()));
        assert_eq!((second.forward, second.detach), (Vec::new(), true));
        assert!(!filter.prefix_pending);

        let third = FilteredAttachInput::from((&mut filter, [0x02, b'x'].as_slice()));
        assert_eq!((third.forward, third.detach), (vec![0x02, b'x'], false));
        let fourth = FilteredAttachInput::from((&mut filter, [0x02, 0x02].as_slice()));
        assert_eq!((fourth.forward, fourth.detach), (vec![0x02], false));
    }
}
