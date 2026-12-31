use std::fmt::{Display, Formatter, Result as FmtResult};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use rkyv::rancor;
use rkyv::util::AlignedVec;
use tokio::time;
use vmux_api::protocol::{SharedFailure, SharedMessage, SharedResponse};
use vmux_api::session::{ClientOpId, CreatedChatReceipt, RemoteMediaEntry, SessionId};
use vmux_transport::framing::{Frame, FrameBody, FrameStream, FrameStreamAccept, FrameStreamOpen};
use vmux_transport::quic::MessageType;
use vmux_ui::i18n::translate;

use super::quic::{ConnectedFuture, QuicError, QuicSession};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ApiError {
    Unauthorized,
    NotFound,
    Message(String),
}

impl Display for ApiError {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Unauthorized => f.write_str(&translate("mobile-error-pairing-expired")),
            Self::NotFound => f.write_str(&translate("mobile-error-not-offered")),
            Self::Message(message) => f.write_str(message),
        }
    }
}

impl From<QuicError> for ApiError {
    fn from(error: QuicError) -> Self {
        match error {
            QuicError::Unauthorized => Self::Unauthorized,
            QuicError::Refused(SharedFailure::NotFound) => Self::NotFound,
            other => Self::Message(other.to_string()),
        }
    }
}

pub(super) struct QuicRpc(pub(super) QuicSession);

pub(super) type RpcRequestFn = Box<
    dyn FnOnce(
            SharedMessage,
        ) -> Pin<Box<dyn Future<Output = Result<SharedResponse, QuicError>> + Send>>
        + Send,
>;

impl From<QuicRpc> for RpcRequestFn {
    fn from(rpc: QuicRpc) -> Self {
        Box::new(move |message| {
            Box::pin(async move {
                let connection = ConnectedFuture::from(&rpc.0).await?;
                time::timeout(Duration::from_secs(15), async {
                    let (mut send, mut recv) = connection
                        .open_bi()
                        .await
                        .map_err(|error| QuicError::Transport(error.to_string()))?;
                    let body = rkyv::to_bytes::<rancor::Error>(&message)
                        .map_err(|error| QuicError::Transport(error.to_string()))?;
                    let frame = Frame {
                        message_type: MessageType::CONTROL_REQUEST,
                        body: body.to_vec(),
                    };
                    FrameStreamOpen {
                        stream: FrameStream::CONTROL,
                        writer: &mut send,
                        frame: &frame,
                    }
                    .await
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                    send.finish()
                        .map_err(|error| QuicError::Transport(error.to_string()))?;
                    let answer = FrameStreamAccept {
                        stream: FrameStream::CONTROL,
                        reader: &mut recv,
                    }
                    .await
                    .map_err(|_| QuicError::from(&connection))?;
                    let FrameBody(body) =
                        FrameBody::try_from((&answer, MessageType::CONTROL_RESPONSE))
                            .map_err(|_| QuicError::from(&connection))?;
                    let mut aligned = AlignedVec::<16>::with_capacity(body.len());
                    aligned.extend_from_slice(body);
                    let response = rkyv::from_bytes::<SharedResponse, rancor::Error>(&aligned)
                        .map_err(|error| QuicError::Transport(error.to_string()))?;
                    match response {
                        SharedResponse::Failed(failure) => Err(QuicError::Refused(failure)),
                        other => Ok(other),
                    }
                })
                .await
                .map_err(|_| QuicError::Transport("remote request timed out".to_string()))?
            })
        })
    }
}

pub(super) type RpcApplyFn = Box<
    dyn FnOnce(SharedMessage) -> Pin<Box<dyn Future<Output = Result<(), ApiError>> + Send>> + Send,
>;

impl From<QuicRpc> for RpcApplyFn {
    fn from(rpc: QuicRpc) -> Self {
        Box::new(move |request| {
            Box::pin(async move {
                match RpcRequestFn::from(rpc)(request).await {
                    Ok(SharedResponse::Ok | SharedResponse::AlreadyApplied) => Ok(()),
                    Ok(_) => Err(ApiError::Message(translate(
                        "mobile-error-unexpected-answer",
                    ))),
                    Err(error) => Err(error.into()),
                }
            })
        })
    }
}

pub(super) type RpcBrokerJsonFn = Box<
    dyn FnOnce(SharedMessage) -> Pin<Box<dyn Future<Output = Result<String, ApiError>> + Send>>
        + Send,
>;

impl From<QuicRpc> for RpcBrokerJsonFn {
    fn from(rpc: QuicRpc) -> Self {
        Box::new(move |request| {
            Box::pin(async move {
                match RpcRequestFn::from(rpc)(request).await {
                    Ok(SharedResponse::BrokerJson(json)) => Ok(json),
                    Ok(_) => Err(ApiError::Message(translate(
                        "mobile-error-unexpected-answer",
                    ))),
                    Err(error) => Err(error.into()),
                }
            })
        })
    }
}

pub(super) type RpcMediaFn = Box<
    dyn FnOnce(
            String,
            String,
        )
            -> Pin<Box<dyn Future<Output = Result<Vec<RemoteMediaEntry>, ApiError>> + Send>>
        + Send,
>;

impl From<QuicRpc> for RpcMediaFn {
    fn from(rpc: QuicRpc) -> Self {
        Box::new(move |sid, query| {
            Box::pin(async move {
                match RpcRequestFn::from(rpc)(SharedMessage::AgentListMedia { sid, query }).await {
                    Ok(SharedResponse::Media(entries)) => Ok(entries),
                    Ok(_) => Err(ApiError::Message(translate(
                        "mobile-error-unexpected-answer",
                    ))),
                    Err(error) => Err(error.into()),
                }
            })
        })
    }
}

pub(super) type CreatedChatParser = Box<
    dyn Fn(&ClientOpId, Result<SharedResponse, QuicError>) -> Result<SessionId, ApiError> + Send,
>;

impl From<QuicRpc> for CreatedChatParser {
    fn from(_: QuicRpc) -> Self {
        Box::new(|expected_op_id, outcome| match outcome {
            Ok(SharedResponse::BrokerJson(json)) => {
                CreatedChatReceipt::try_from((expected_op_id, json.as_str()))
                    .map(|receipt| receipt.session_id)
                    .map_err(|()| ApiError::Message(translate("mobile-error-unexpected-answer")))
            }
            Ok(SharedResponse::Ok | SharedResponse::AlreadyApplied) => Err(ApiError::NotFound),
            Ok(_) => Err(ApiError::Message(translate(
                "mobile-error-unexpected-answer",
            ))),
            Err(error) => Err(error.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use vmux_transport::{ClientCredential, DeviceId};

    use super::*;
    use crate::client::credentials::Credentials;

    #[test]
    fn create_chat_receipt_requires_matching_operation_id_and_non_empty_session_id() {
        let session = QuicSession::try_from(Credentials {
            base_url: "https://127.0.0.1:8787".to_string(),
            relay_token: "relay".to_string(),
            credential: Some(ClientCredential::Pairing("pair".to_string())),
            client_id: DeviceId::from("phone-a"),
            fingerprint: "deadbeef".to_string(),
            device: "mac-a".to_string(),
        })
        .unwrap();
        let parse = CreatedChatParser::from(QuicRpc(session));
        let op = ClientOpId::new("mobile:1:1");
        let valid = parse(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:1","session_id":"sid-42"}"#.to_string(),
            )),
        );
        assert_eq!(valid, Ok(SessionId::new("sid-42")));

        let mismatched = parse(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:2","session_id":"sid-42"}"#.to_string(),
            )),
        );
        assert!(mismatched.is_err());

        let empty_sid = parse(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:1","session_id":"   "}"#.to_string(),
            )),
        );
        assert!(empty_sid.is_err());

        let legacy_ok = parse(&op, Ok(SharedResponse::Ok));
        assert_eq!(legacy_ok, Err(ApiError::NotFound));
    }
}
