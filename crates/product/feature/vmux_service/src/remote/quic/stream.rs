use std::time::Duration;

use rkyv::rancor;
use rkyv::util::AlignedVec;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinSet;
use tokio::time;
use vmux_api::protocol::{ServiceMessage, SharedEvent, SharedMessage};
use vmux_transport::framing::{Frame, FrameStream};
use vmux_transport::quic::MessageType;

use super::{Rejection, RemoteState};

pub(super) struct ControlStream {
    send: quinn::SendStream,
    recv: quinn::RecvStream,
}

impl ControlStream {
    pub(super) fn new(send: quinn::SendStream, recv: quinn::RecvStream) -> Self {
        Self { send, recv }
    }

    pub(super) fn spawn_bounded(mut self, streams: &mut JoinSet<()>, state: &RemoteState) {
        if streams.len() < 128 {
            streams.spawn(self.dispatch(state.clone()));
            return;
        }
        let code = super::CloseCode::ProtocolError.as_u32().into();
        let _ = self.send.reset(code);
        let _ = self.recv.stop(code);
    }

    pub(super) async fn dispatch(mut self, state: RemoteState) {
        let frame = match time::timeout(
            Duration::from_secs(15),
            FrameStream::CONTROL.accept(&mut self.recv),
        )
        .await
        {
            Ok(Ok(frame)) => frame,
            Ok(Err(error)) => {
                self.refuse(Rejection::from(error));
                return;
            }
            Err(_) => {
                self.refuse(Rejection::Malformed);
                return;
            }
        };
        match frame.message_type {
            MessageType::CONTROL_REQUEST | MessageType::SESSION_EVENTS => {}
            unserved => {
                tracing::debug!(
                    ?unserved,
                    "remote quic: stream refused, unserved message type"
                );
                self.refuse(Rejection::Malformed);
                return;
            }
        }

        let mut aligned = AlignedVec::<16>::with_capacity(frame.body.len());
        aligned.extend_from_slice(&frame.body);
        let Ok(request) = rkyv::from_bytes::<SharedMessage, rancor::Error>(&aligned) else {
            self.refuse(Rejection::Malformed);
            return;
        };

        if frame.message_type == MessageType::SESSION_EVENTS {
            let Some(events) = SessionEvents::new(state, request) else {
                return;
            };
            events.stream(self.send).await;
            return;
        }

        let response = state.remote.dispatch(request).await;
        let Ok(encoded) = rkyv::to_bytes::<rancor::Error>(&response) else {
            self.refuse(Rejection::Malformed);
            return;
        };
        let frame = Frame::new(MessageType::CONTROL_RESPONSE, encoded.to_vec());
        if FrameStream::CONTROL
            .open(&mut self.send, &frame)
            .await
            .is_ok()
        {
            let _ = self.send.finish();
        }
    }

    fn refuse(&mut self, rejection: Rejection) {
        let code = quinn::VarInt::from(rejection.close_code().as_u32());
        let _ = self.send.reset(code);
        let _ = self.recv.stop(code);
    }
}

struct SessionEvents {
    state: RemoteState,
    sid: String,
}

impl SessionEvents {
    fn new(state: RemoteState, request: SharedMessage) -> Option<Self> {
        let sid = state.remote.subscription(&request)?;
        Some(Self { state, sid })
    }

    async fn stream(self, send: quinn::SendStream) {
        let Some(mut events) = self.state.remote.subscribe(self.sid.clone()).await else {
            let mut writer = SessionEventWriter::new(send);
            writer.finish();
            return;
        };
        let mut writer = SessionEventWriter::new(send);
        if let Some(snapshot) = self.snapshot().await
            && writer.write(&snapshot).await.is_err()
        {
            return;
        }

        loop {
            let received = tokio::select! {
                _ = writer.stopped() => return,
                received = events.recv() => received,
            };
            match received {
                Ok(message) => {
                    let ServiceMessage::Shared(event) = message else {
                        continue;
                    };
                    let Some(event) = self.state.remote.resolve(self.sid.clone(), event).await
                    else {
                        continue;
                    };
                    if writer.write(&event).await.is_err() {
                        return;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    let Some(snapshot) = self.snapshot().await else {
                        return;
                    };
                    if writer.write(&snapshot).await.is_err() {
                        return;
                    }
                }
                Err(RecvError::Closed) => {
                    writer.finish();
                    return;
                }
            }
        }
    }

    async fn snapshot(&self) -> Option<SharedEvent> {
        self.state.remote.snapshot(self.sid.clone()).await
    }
}

struct SessionEventWriter {
    send: quinn::SendStream,
    opened: bool,
}

impl SessionEventWriter {
    fn new(send: quinn::SendStream) -> Self {
        Self {
            send,
            opened: false,
        }
    }

    async fn stopped(&mut self) {
        let _ = self.send.stopped().await;
    }

    async fn write(&mut self, event: &SharedEvent) -> Result<(), ()> {
        let bytes = rkyv::to_bytes::<rancor::Error>(event).map_err(|_| ())?;
        let frame = Frame::new(MessageType::SESSION_EVENT, bytes.to_vec());
        let written = if self.opened {
            FrameStream::CONTROL.send(&mut self.send, &frame).await
        } else {
            self.opened = true;
            FrameStream::CONTROL.open(&mut self.send, &frame).await
        };
        written.map_err(|_| ())
    }

    fn finish(&mut self) {
        let _ = self.send.finish();
    }
}
