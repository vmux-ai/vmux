use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use rkyv::rancor;
use rkyv::util::AlignedVec;
use tokio::sync::broadcast::error::RecvError;
use tokio::time;
use vmux_api::protocol::{ServiceMessage, SharedMessage};
use vmux_transport::framing::{
    Frame, FrameStream, FrameStreamAccept, FrameStreamOpen, FrameStreamSend,
};
use vmux_transport::quic::MessageType;

use super::{CloseCode, Rejection, RemoteState};

pub(super) struct ControlStream {
    pub(super) send: quinn::SendStream,
    pub(super) recv: quinn::RecvStream,
    pub(super) state: RemoteState,
}

impl IntoFuture for ControlStream {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let refuse = |send: &mut quinn::SendStream,
                          recv: &mut quinn::RecvStream,
                          rejection: Rejection| {
                let code = quinn::VarInt::from(u32::from(CloseCode::from(rejection)));
                let _ = send.reset(code);
                let _ = recv.stop(code);
            };
            let frame = match time::timeout(
                Duration::from_secs(15),
                FrameStreamAccept {
                    stream: FrameStream::CONTROL,
                    reader: &mut self.recv,
                },
            )
            .await
            {
                Ok(Ok(frame)) => frame,
                Ok(Err(error)) => {
                    refuse(&mut self.send, &mut self.recv, Rejection::from(error));
                    return;
                }
                Err(_) => {
                    refuse(&mut self.send, &mut self.recv, Rejection::Malformed);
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
                    refuse(&mut self.send, &mut self.recv, Rejection::Malformed);
                    return;
                }
            }

            let mut aligned = AlignedVec::<16>::with_capacity(frame.body.len());
            aligned.extend_from_slice(&frame.body);
            let Ok(request) = rkyv::from_bytes::<SharedMessage, rancor::Error>(&aligned) else {
                refuse(&mut self.send, &mut self.recv, Rejection::Malformed);
                return;
            };

            if frame.message_type == MessageType::SESSION_EVENTS {
                if let Ok(events) = SessionEvents::try_from((self.state, request, self.send)) {
                    events.await;
                }
                return;
            }

            let response = (self.state.remote.dispatch)(request).await;
            let Ok(encoded) = rkyv::to_bytes::<rancor::Error>(&response) else {
                refuse(&mut self.send, &mut self.recv, Rejection::Malformed);
                return;
            };
            let frame = Frame {
                message_type: MessageType::CONTROL_RESPONSE,
                body: encoded.to_vec(),
            };
            if (FrameStreamOpen {
                stream: FrameStream::CONTROL,
                writer: &mut self.send,
                frame: &frame,
            })
            .await
            .is_ok()
            {
                let _ = self.send.finish();
            }
        })
    }
}

struct SessionEvents {
    state: RemoteState,
    sid: String,
    send: quinn::SendStream,
}

impl TryFrom<(RemoteState, SharedMessage, quinn::SendStream)> for SessionEvents {
    type Error = ();

    fn try_from(
        (state, request, send): (RemoteState, SharedMessage, quinn::SendStream),
    ) -> Result<Self, ()> {
        let SharedMessage::AgentAttach { sid } = request else {
            return Err(());
        };
        Ok(Self { state, sid, send })
    }
}

impl IntoFuture for SessionEvents {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(mut events) = (self.state.remote.subscribe)(self.sid.clone()).await else {
                let _ = self.send.finish();
                return;
            };
            let mut pending = (self.state.remote.snapshot)(self.sid.clone()).await;
            let mut opened = false;

            loop {
                if let Some(event) = pending.take() {
                    let Ok(bytes) = rkyv::to_bytes::<rancor::Error>(&event) else {
                        return;
                    };
                    let frame = Frame {
                        message_type: MessageType::SESSION_EVENT,
                        body: bytes.to_vec(),
                    };
                    let written = if opened {
                        FrameStreamSend {
                            stream: FrameStream::CONTROL,
                            writer: &mut self.send,
                            frame: &frame,
                        }
                        .await
                    } else {
                        opened = true;
                        FrameStreamOpen {
                            stream: FrameStream::CONTROL,
                            writer: &mut self.send,
                            frame: &frame,
                        }
                        .await
                    };
                    if written.is_err() {
                        return;
                    }
                }
                let received = tokio::select! {
                    _ = self.send.stopped() => return,
                    received = events.recv() => received,
                };
                match received {
                    Ok(ServiceMessage::Shared(event)) => {
                        pending = (self.state.remote.resolve)(self.sid.clone(), event).await;
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        let Some(snapshot) = (self.state.remote.snapshot)(self.sid.clone()).await
                        else {
                            return;
                        };
                        pending = Some(snapshot);
                    }
                    Err(RecvError::Closed) => {
                        let _ = self.send.finish();
                        return;
                    }
                }
            }
        })
    }
}
