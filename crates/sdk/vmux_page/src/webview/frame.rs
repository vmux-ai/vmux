use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use tracing::error;

use crate::webview::dom_request::QueuedDomRequest;

#[derive(Clone)]
pub(crate) struct PageFrame {
    requests: Vec<QueuedDomRequest>,
    edits: Vec<u8>,
}

impl From<(Vec<QueuedDomRequest>, Vec<u8>)> for PageFrame {
    fn from((requests, edits): (Vec<QueuedDomRequest>, Vec<u8>)) -> Self {
        Self { requests, edits }
    }
}

impl PageFrame {
    pub(crate) fn requests(&self) -> &[QueuedDomRequest] {
        &self.requests
    }
}

impl From<PageFrame> for Vec<u8> {
    fn from(frame: PageFrame) -> Self {
        let requests = match serde_json::to_vec(&frame.requests) {
            Ok(requests) => requests,
            Err(error) => {
                error!("vmux_page: dom requests would not serialize: {error}");
                b"[]".to_vec()
            }
        };

        let mut body = Self::with_capacity(4 + requests.len() + frame.edits.len());
        body.extend_from_slice(&(requests.len() as u32).to_le_bytes());
        body.extend_from_slice(&requests);
        body.extend_from_slice(&frame.edits);

        body
    }
}

#[derive(Serialize)]
pub(crate) struct InitialFrame {
    revision: String,
    sequence: String,
    epoch: String,
    capability: String,
    interactive: bool,
    body: String,
}

impl From<(PageFrame, (u64, u64, u64, u64), bool)> for InitialFrame {
    fn from((frame, identity, interactive): (PageFrame, (u64, u64, u64, u64), bool)) -> Self {
        Self {
            revision: identity.0.to_string(),
            sequence: identity.1.to_string(),
            epoch: identity.2.to_string(),
            capability: identity.3.to_string(),
            interactive,
            body: STANDARD.encode(Vec::<u8>::from(frame)),
        }
    }
}

impl InitialFrame {
    pub(crate) fn script(&self) -> String {
        let frame = serde_json::to_string(self).expect("initial page frame is serializable");
        format!("globalThis.__vmuxInitialFrame={frame};")
    }
}

#[cfg(test)]
mod tests {
    use std::str;

    use super::*;
    use crate::webview::dom_request::{DomRequest, RequestQueue};

    #[test]
    fn the_length_prefix_locates_the_edits_the_page_has_to_run() {
        let edits = vec![9u8, 8, 7, 0, 255];
        let requests = RequestQueue::default();
        let body = Vec::<u8>::from(PageFrame::from((
            vec![QueuedDomRequest::from((
                &requests,
                DomRequest::Focus {
                    element: "prompt".to_string(),
                },
            ))],
            edits.clone(),
        )));

        let length = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
        let requests = str::from_utf8(&body[4..4 + length]).unwrap();

        assert!(requests.contains(r#""kind":"focus""#));
        assert!(requests.contains(r#""element":"prompt""#));
        assert_eq!(&body[4 + length..], &edits);
    }

    #[test]
    fn a_frame_carrying_only_edits_still_says_where_they_start() {
        let body = Vec::<u8>::from(PageFrame::from((Vec::new(), vec![1u8, 2, 3])));

        let length = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;

        assert_eq!(&body[4..4 + length], b"[]");
        assert_eq!(&body[4 + length..], &[1u8, 2, 3]);
    }
}
