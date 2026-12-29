use std::fmt::{Display, Formatter, Result as FmtResult};
use std::time::Duration;

use rkyv::rancor;
use rkyv::util::AlignedVec;
use serde::de::DeserializeOwned;
use tokio::time;
use vmux_api::protocol::{SharedFailure, SharedMessage, SharedResponse};
use vmux_api::session::{ClientOpId, CreatedChatReceipt, RemoteMediaEntry, SessionId};
use vmux_transport::framing::{Frame, FrameStream};
use vmux_transport::quic::MessageType;
use vmux_ui::i18n::translate;

use super::quic::{QuicError, QuicSession};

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

impl QuicRpc {
    pub(super) async fn request(
        &self,
        message: SharedMessage,
    ) -> Result<SharedResponse, QuicError> {
        let connection = self.0.connected().await?;
        time::timeout(Duration::from_secs(15), async {
            let (mut send, mut recv) = connection
                .open_bi()
                .await
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            let body = rkyv::to_bytes::<rancor::Error>(&message)
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            let frame = Frame::new(MessageType::CONTROL_REQUEST, body.to_vec());
            FrameStream::CONTROL
                .open(&mut send, &frame)
                .await
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            send.finish()
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            let answer = FrameStream::CONTROL
                .accept(&mut recv)
                .await
                .map_err(|_| QuicError::from_close(&connection))?;
            let body = answer
                .body_of(MessageType::CONTROL_RESPONSE)
                .map_err(|_| QuicError::from_close(&connection))?;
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
    }

    pub(super) async fn apply(&self, request: SharedMessage) -> Result<(), ApiError> {
        match self.request(request).await {
            Ok(SharedResponse::Ok | SharedResponse::AlreadyApplied) => Ok(()),
            Ok(_) => Err(ApiError::Message(translate(
                "mobile-error-unexpected-answer",
            ))),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) async fn broker_json<T: DeserializeOwned>(
        &self,
        request: SharedMessage,
    ) -> Result<T, ApiError> {
        match self.request(request).await {
            Ok(SharedResponse::BrokerJson(json)) => {
                serde_json::from_str(&json).map_err(|error| ApiError::Message(error.to_string()))
            }
            Ok(_) => Err(ApiError::Message(translate(
                "mobile-error-unexpected-answer",
            ))),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) async fn media(
        &self,
        sid: String,
        query: String,
    ) -> Result<Vec<RemoteMediaEntry>, ApiError> {
        match self
            .request(SharedMessage::AgentListMedia { sid, query })
            .await
        {
            Ok(SharedResponse::Media(entries)) => Ok(entries),
            Ok(_) => Err(ApiError::Message(translate(
                "mobile-error-unexpected-answer",
            ))),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn created_chat(
        expected_op_id: &ClientOpId,
        outcome: Result<SharedResponse, QuicError>,
    ) -> Result<SessionId, ApiError> {
        match outcome {
            Ok(SharedResponse::BrokerJson(json)) => {
                CreatedChatReceipt::parse(expected_op_id, &json)
                    .ok_or_else(|| ApiError::Message(translate("mobile-error-unexpected-answer")))
            }
            Ok(SharedResponse::Ok | SharedResponse::AlreadyApplied) => Err(ApiError::NotFound),
            Ok(_) => Err(ApiError::Message(translate(
                "mobile-error-unexpected-answer",
            ))),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_chat_receipt_requires_matching_operation_id_and_non_empty_session_id() {
        let op = ClientOpId::new("mobile:1:1");
        let valid = QuicRpc::created_chat(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:1","session_id":"sid-42"}"#.to_string(),
            )),
        );
        assert_eq!(valid, Ok(SessionId::new("sid-42")));

        let mismatched = QuicRpc::created_chat(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:2","session_id":"sid-42"}"#.to_string(),
            )),
        );
        assert!(mismatched.is_err());

        let empty_sid = QuicRpc::created_chat(
            &op,
            Ok(SharedResponse::BrokerJson(
                r#"{"client_op_id":"mobile:1:1","session_id":"   "}"#.to_string(),
            )),
        );
        assert!(empty_sid.is_err());

        let legacy_ok = QuicRpc::created_chat(&op, Ok(SharedResponse::Ok));
        assert_eq!(legacy_ok, Err(ApiError::NotFound));
    }
}
