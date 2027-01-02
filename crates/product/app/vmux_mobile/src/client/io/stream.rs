use std::future::Future;
use std::pin::Pin;

use quinn::{Connection, RecvStream};
use rkyv::rancor;
use rkyv::util::AlignedVec;
use vmux_api::protocol::SharedEvent;
use vmux_transport::framing::{Frame, FrameBody, FrameStream, FrameStreamAccept, FrameStreamNext};
use vmux_transport::quic::{CloseCode, MessageType};

use super::quic::QuicError;

#[derive(Debug)]
pub(super) enum StreamFrame {
    Event(Box<SharedEvent>),
    Malformed,
    Ended,
    Refused(QuicError),
}

impl From<&Frame> for StreamFrame {
    fn from(frame: &Frame) -> Self {
        let Ok(FrameBody(body)) = FrameBody::try_from((frame, MessageType::SESSION_EVENT)) else {
            return Self::Malformed;
        };
        let mut aligned = AlignedVec::<16>::with_capacity(body.len());
        aligned.extend_from_slice(body);
        rkyv::from_bytes::<SharedEvent, rancor::Error>(&aligned)
            .map_or(Self::Malformed, |event| Self::Event(Box::new(event)))
    }
}

pub(crate) struct Subscription {
    pub(super) connection: Connection,
    pub(super) recv: RecvStream,
    pub(super) opened: bool,
}

impl From<&mut Subscription> for bool {
    fn from(subscription: &mut Subscription) -> Self {
        subscription
            .recv
            .stop(u32::from(CloseCode::Normal).into())
            .is_ok()
    }
}

pub(super) type NextFrameFuture<'a> = Pin<Box<dyn Future<Output = StreamFrame> + Send + 'a>>;

impl<'a> From<&'a mut Subscription> for NextFrameFuture<'a> {
    fn from(subscription: &'a mut Subscription) -> Self {
        Box::pin(async move {
            let frame = if subscription.opened {
                match (FrameStreamNext {
                    stream: FrameStream::CONTROL,
                    reader: &mut subscription.recv,
                })
                .await
                {
                    Ok(Some(frame)) => frame,
                    Ok(None) => return StreamFrame::Ended,
                    Err(_) => {
                        return if subscription.connection.close_reason().is_some() {
                            StreamFrame::Refused(QuicError::from(&subscription.connection))
                        } else {
                            StreamFrame::Ended
                        };
                    }
                }
            } else {
                subscription.opened = true;
                match (FrameStreamAccept {
                    stream: FrameStream::CONTROL,
                    reader: &mut subscription.recv,
                })
                .await
                {
                    Ok(frame) => frame,
                    Err(_) => {
                        return if subscription.connection.close_reason().is_some() {
                            StreamFrame::Refused(QuicError::from(&subscription.connection))
                        } else {
                            StreamFrame::Ended
                        };
                    }
                }
            };
            StreamFrame::from(&frame)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_session_event_frame_is_distinct_from_clean_end() {
        let wrong_type = Frame {
            message_type: MessageType::CONTROL_RESPONSE,
            body: vec![1, 2, 3],
        };
        assert!(matches!(
            StreamFrame::from(&wrong_type),
            StreamFrame::Malformed
        ));

        let invalid_payload = Frame {
            message_type: MessageType::SESSION_EVENT,
            body: vec![0xff, 0x00, 0x13],
        };
        assert!(matches!(
            StreamFrame::from(&invalid_payload),
            StreamFrame::Malformed
        ));
    }
}
