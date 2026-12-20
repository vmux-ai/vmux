use tracing::{error, warn};

use super::Dom;
use crate::EventRequest;
use crate::webview::dom_request::QueuedDomRequest;
use crate::webview::embed::LifecycleUpdate;
use crate::webview::frame::PageFrame;

pub(super) const FRAME_APPLIED: &str = "x-vmux-applied-frame";
pub(super) const FRAME_FAILED: &str = "x-vmux-failed-frame";
pub(super) const FRAME_SEQUENCE: &str = "x-vmux-frame";
pub(super) const FRAME_EPOCH: &str = "x-vmux-frame-epoch";
pub(super) const FRAME_CAPABILITY: &str = "x-vmux-frame-capability";
pub(super) const NAVIGATION_REVISION: &str = "x-vmux-navigation";

pub(super) enum EventAdmission {
    Accepted(EventRequest),
    Deferred(EventRequest),
    Refused,
    Invalid,
}

impl EventAdmission {
    pub(super) fn admit(
        headers: &wry::http::HeaderMap,
        navigation_revision: u64,
        ipc_epoch: u64,
        blocked: bool,
    ) -> Self {
        let revision_matches = headers
            .get(NAVIGATION_REVISION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            == Some(navigation_revision);
        let epoch_matches = headers
            .get("x-vmux-ipc-epoch")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            == Some(ipc_epoch);
        if !revision_matches || !epoch_matches {
            return Self::Refused;
        }
        let Some(payload) = headers
            .get(EventRequest::HEADER)
            .and_then(|value| value.to_str().ok())
        else {
            return if blocked {
                Self::Refused
            } else {
                Self::Invalid
            };
        };
        let event = match EventRequest::from_header(payload) {
            Ok(event) => event,
            Err(error) => {
                warn!("vmux_page: {error}");
                return if blocked {
                    Self::Refused
                } else {
                    Self::Invalid
                };
            }
        };
        if blocked {
            return if event.deferred_while_blocked() {
                Self::Deferred(event)
            } else {
                Self::Refused
            };
        }
        Self::Accepted(event)
    }
}

pub(super) struct DeliveredFrame {
    pub(super) sequence: u64,
    pub(super) revision: u64,
    pub(super) failures: u8,
    pub(super) requests: Vec<QueuedDomRequest>,
}

impl DeliveredFrame {
    pub(super) fn from_frame(
        frame: &PageFrame,
        sequence: u64,
        revision: u64,
        failures: u8,
    ) -> Self {
        let requests = frame
            .requests()
            .iter()
            .filter(|request| request.retryable())
            .cloned()
            .collect();
        Self {
            sequence,
            revision,
            failures,
            requests,
        }
    }

    pub(super) fn record_failure(
        slot: &mut Option<Self>,
        sequence: u64,
    ) -> Option<(u64, u8, Vec<QueuedDomRequest>)> {
        let frame = slot.as_mut().filter(|frame| frame.sequence == sequence)?;
        frame.failures = frame.failures.saturating_add(1);
        Some((frame.revision, frame.failures, frame.requests.clone()))
    }
}

pub(super) struct FramePoll {
    pub(super) revision: u64,
    pub(super) epoch: u64,
    pub(super) capability: u64,
    pub(super) acknowledged: Option<u64>,
    pub(super) failed: Option<u64>,
}

impl FramePoll {
    pub(super) fn from(request: &wry::http::Request<Vec<u8>>) -> Option<Self> {
        let headers = request.headers();
        let revision = headers
            .get(NAVIGATION_REVISION)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()?;
        let epoch = headers
            .get(FRAME_EPOCH)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()?;
        let capability = headers
            .get(FRAME_CAPABILITY)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()?;
        let acknowledged = Self::sequence(headers, FRAME_APPLIED);
        let failed = Self::sequence(headers, FRAME_FAILED);
        if acknowledged.is_some() && failed.is_some() {
            return None;
        }
        Some(Self {
            revision,
            epoch,
            capability,
            acknowledged,
            failed,
        })
    }

    fn sequence(headers: &wry::http::HeaderMap, name: &str) -> Option<u64> {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|sequence| *sequence != 0)
    }

    pub(super) fn accepted_by(&self, dom: &Dom) -> bool {
        if self.epoch != dom.ipc_epoch.get() || self.capability != dom.frame_capability {
            return false;
        }
        if self.revision == dom.navigation_revision.get() {
            return true;
        }
        self.revision == 0
            && self.acknowledged.is_none()
            && self.failed.is_none()
            && dom.delivered_frame.borrow().is_none()
    }

    pub(super) fn acknowledge(&self, dom: &Dom) -> bool {
        if !self.accepted_by(dom) {
            return false;
        }
        let Some(sequence) = self.acknowledged else {
            return false;
        };
        let revision = {
            let mut delivered = dom.delivered_frame.borrow_mut();
            if delivered
                .as_ref()
                .is_none_or(|frame| frame.sequence != sequence)
            {
                return false;
            }
            delivered.take().unwrap().revision
        };
        dom.page_flushed();
        dom.lifecycle
            .update(LifecycleUpdate::FrameApplied(revision));
        true
    }
}

pub(super) struct FrameResponse(wry::RequestAsyncResponder);

impl FrameResponse {
    pub(super) fn new(responder: wry::RequestAsyncResponder) -> Self {
        Self(responder)
    }

    pub(super) fn json(self, body: Vec<u8>) {
        let response = wry::http::Response::builder()
            .header(wry::http::header::CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap_or_else(|_| wry::http::Response::new(Vec::new()));
        self.0.respond(response);
    }

    pub(super) fn refuse(self, revision: u64, epoch: u64, capability: u64, sequence: u64) {
        let response = wry::http::Response::builder()
            .status(wry::http::StatusCode::PRECONDITION_FAILED)
            .header(NAVIGATION_REVISION, revision.to_string())
            .header(FRAME_EPOCH, epoch.to_string())
            .header(FRAME_CAPABILITY, capability.to_string())
            .header(FRAME_SEQUENCE, sequence.to_string())
            .body(Vec::new())
            .unwrap_or_else(|_| wry::http::Response::new(Vec::new()));
        self.0.respond(response);
    }

    pub(super) fn conflict(self) {
        let response = wry::http::Response::builder()
            .status(wry::http::StatusCode::CONFLICT)
            .body(Vec::new())
            .unwrap_or_else(|_| wry::http::Response::new(Vec::new()));
        self.0.respond(response);
    }

    pub(super) fn frame(self, frame: PageFrame, identity: Option<(u64, u64, u64, u64)>) {
        let mut builder = wry::http::Response::builder()
            .header(wry::http::header::CONTENT_TYPE, "application/octet-stream");
        if let Some((revision, sequence, epoch, capability)) = identity {
            builder = builder.header(NAVIGATION_REVISION, revision.to_string());
            builder = builder
                .header(FRAME_SEQUENCE, sequence.to_string())
                .header(FRAME_EPOCH, epoch.to_string())
                .header(FRAME_CAPABILITY, capability.to_string());
        }
        match builder.body(Vec::<u8>::from(frame)) {
            Ok(response) => self.0.respond(response),
            Err(error) => {
                error!("vmux_page: a frame would not build a response: {error}");
                self.0.respond(wry::http::Response::new(Vec::new()));
            }
        }
    }
}
