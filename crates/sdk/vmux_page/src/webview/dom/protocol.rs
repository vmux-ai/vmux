use tracing::{error, warn};
use wry::RequestAsyncResponder;
use wry::http::{HeaderMap, Request, Response, StatusCode, header::CONTENT_TYPE};

use super::{CancelledReads, Dom, NextFrame, RestartedRendering};
use crate::EventRequest;
use crate::page_dom::DomRebound;
use crate::webview::dom_request::{DomRequest, QueuedDomRequest, TakenDomRequests};
use crate::webview::embed::LifecycleUpdate;
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::PageFrame;

pub(super) const FRAME_APPLIED: &str = "x-vmux-applied-frame";
pub(super) const FRAME_FAILED: &str = "x-vmux-failed-frame";
pub(super) const FRAME_SEQUENCE: &str = "x-vmux-frame";
pub(super) const FRAME_EPOCH: &str = "x-vmux-frame-epoch";
pub(super) const FRAME_CAPABILITY: &str = "x-vmux-frame-capability";
pub(super) const NAVIGATION_REVISION: &str = "x-vmux-navigation";

pub(crate) enum EventAdmission {
    Accepted(EventRequest),
    Deferred(EventRequest),
    Refused,
    Invalid,
}

impl From<(&HeaderMap, u64, u64, bool)> for EventAdmission {
    fn from(
        (headers, navigation_revision, ipc_epoch, blocked): (&HeaderMap, u64, u64, bool),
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
        let event = match EventRequest::try_from(payload) {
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
            let defer = matches!(
                (event.0.name.as_str(), &event.0.data),
                ("error" | "load", dioxus_html::EventData::Image(_))
                    | ("mounted", dioxus_html::EventData::Mounted)
                    | ("resize", dioxus_html::EventData::Resize(_))
            );
            return if defer {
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

impl From<(&PageFrame, u64, u64, u8)> for DeliveredFrame {
    fn from((frame, sequence, revision, failures): (&PageFrame, u64, u64, u8)) -> Self {
        let requests = frame
            .requests
            .iter()
            .filter(|request| {
                !matches!(
                    request.request,
                    DomRequest::ToggleMedia { .. } | DomRequest::RunScript { .. }
                )
            })
            .cloned()
            .collect();
        Self {
            sequence,
            revision,
            failures,
            requests,
        }
    }
}

pub(super) struct FramePoll {
    pub(super) revision: u64,
    pub(super) epoch: u64,
    pub(super) capability: u64,
    pub(super) acknowledged: Option<u64>,
    pub(super) failed: Option<u64>,
}

impl TryFrom<&Request<Vec<u8>>> for FramePoll {
    type Error = ();

    fn try_from(request: &Request<Vec<u8>>) -> Result<Self, Self::Error> {
        let headers = request.headers();
        let revision = headers
            .get(NAVIGATION_REVISION)
            .ok_or(())?
            .to_str()
            .map_err(|_| ())?
            .parse::<u64>()
            .map_err(|_| ())?;
        let epoch = headers
            .get(FRAME_EPOCH)
            .ok_or(())?
            .to_str()
            .map_err(|_| ())?
            .parse::<u64>()
            .map_err(|_| ())?;
        let capability = headers
            .get(FRAME_CAPABILITY)
            .ok_or(())?
            .to_str()
            .map_err(|_| ())?
            .parse::<u64>()
            .map_err(|_| ())?;
        let sequence = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| *value != 0)
        };
        let acknowledged = sequence(FRAME_APPLIED);
        let failed = sequence(FRAME_FAILED);
        if acknowledged.is_some() && failed.is_some() {
            return Err(());
        }
        Ok(Self {
            revision,
            epoch,
            capability,
            acknowledged,
            failed,
        })
    }
}

pub(super) struct FramePollAccepted(pub(super) bool);

impl From<(&FramePoll, &Dom)> for FramePollAccepted {
    fn from((poll, dom): (&FramePoll, &Dom)) -> Self {
        if poll.epoch != dom.ipc_epoch.get() || poll.capability != dom.frame_capability {
            return Self(false);
        }
        if poll.revision == dom.navigation_revision.get() {
            return Self(true);
        }
        Self(
            poll.revision == 0
                && poll.acknowledged.is_none()
                && poll.failed.is_none()
                && dom.delivered_frame.borrow().is_none(),
        )
    }
}

pub(super) struct FramePollAcknowledged(pub(super) bool);

impl From<(&FramePoll, &Dom)> for FramePollAcknowledged {
    fn from((poll, dom): (&FramePoll, &Dom)) -> Self {
        if !FramePollAccepted::from((poll, dom)).0 {
            return Self(false);
        }
        let Some(sequence) = poll.acknowledged else {
            return Self(false);
        };
        let Some(revision) = ({
            dom.delivered_frame
                .borrow_mut()
                .take_if(|frame| frame.sequence == sequence)
                .map(|frame| frame.revision)
        }) else {
            return Self(false);
        };
        if let Ok(mut page) = dom.page.try_borrow_mut() {
            page.unflushed = false;
        }
        (dom.lifecycle.0)(LifecycleUpdate::FrameApplied(revision));
        Self(true)
    }
}

pub(crate) struct FrameResponse;

impl From<RequestAsyncResponder> for FrameResponse {
    fn from(responder: RequestAsyncResponder) -> Self {
        let response = Response::builder()
            .status(StatusCode::CONFLICT)
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
        responder.respond(response);
        Self
    }
}

impl From<(RequestAsyncResponder, Vec<u8>)> for FrameResponse {
    fn from((responder, body): (RequestAsyncResponder, Vec<u8>)) -> Self {
        let response = Response::builder()
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap_or_else(|_| Response::new(Vec::new()));
        responder.respond(response);
        Self
    }
}

impl From<(&Dom, RequestAsyncResponder)> for FrameResponse {
    fn from((dom, responder): (&Dom, RequestAsyncResponder)) -> Self {
        let sequence = dom
            .delivered_frame
            .borrow()
            .as_ref()
            .map_or(0, |frame| frame.sequence);
        let response = Response::builder()
            .status(StatusCode::PRECONDITION_FAILED)
            .header(
                NAVIGATION_REVISION,
                dom.navigation_revision.get().to_string(),
            )
            .header(FRAME_EPOCH, dom.ipc_epoch.get().to_string())
            .header(FRAME_CAPABILITY, dom.frame_capability.to_string())
            .header(FRAME_SEQUENCE, sequence.to_string())
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
        responder.respond(response);
        Self
    }
}

impl From<(&Dom, RequestAsyncResponder, PageFrame, u64, u8)> for FrameResponse {
    fn from(
        (dom, responder, frame, sequence, failures): (
            &Dom,
            RequestAsyncResponder,
            PageFrame,
            u64,
            u8,
        ),
    ) -> Self {
        let revision = dom.navigation_revision.get();
        let epoch = dom.ipc_epoch.get();
        let delivered = DeliveredFrame::from((&frame, sequence, revision, failures));
        *dom.delivered_frame.borrow_mut() = Some(delivered);
        dom.delivered_revision.set(revision);
        (dom.lifecycle.0)(LifecycleUpdate::FrameDelivered(revision));
        let builder = Response::builder()
            .header(CONTENT_TYPE, "application/octet-stream")
            .header(NAVIGATION_REVISION, revision.to_string())
            .header(FRAME_SEQUENCE, sequence.to_string())
            .header(FRAME_EPOCH, epoch.to_string())
            .header(FRAME_CAPABILITY, dom.frame_capability.to_string());
        match builder.body(Vec::<u8>::from(frame)) {
            Ok(response) => responder.respond(response),
            Err(error) => {
                error!("vmux_page: a frame would not build a response: {error}");
                responder.respond(Response::new(Vec::new()));
            }
        }
        Self
    }
}

impl From<&Dom> for FrameResponse {
    fn from(dom: &Dom) -> Self {
        if dom.parked.borrow().is_none() || dom.delivered_frame.borrow().is_some() {
            return Self;
        }
        let Some(frame) = NextFrame::from(dom).0 else {
            return Self;
        };
        let Some(responder) = dom.parked.borrow_mut().take() else {
            return Self;
        };
        let sequence = dom.next_frame_sequence.get().wrapping_add(1).max(1);
        dom.next_frame_sequence.set(sequence);
        Self::from((dom, responder, frame, sequence, 0))
    }
}

impl From<(&Dom, &Request<Vec<u8>>, RequestAsyncResponder)> for FrameResponse {
    fn from((dom, request, responder): (&Dom, &Request<Vec<u8>>, RequestAsyncResponder)) -> Self {
        let Ok(poll) = FramePoll::try_from(request) else {
            warn!(
                "vmux_page: invalid edits poll revision={:?} epoch={:?} capability={:?}",
                request.headers().get(NAVIGATION_REVISION),
                request.headers().get(FRAME_EPOCH),
                request.headers().get(FRAME_CAPABILITY),
            );
            return Self::from((dom, responder));
        };
        if !FramePollAccepted::from((&poll, dom)).0 {
            warn!(
                "vmux_page: stale edits poll revision={} epoch={} capability={} expected_revision={} expected_epoch={} expected_capability={}",
                poll.revision,
                poll.epoch,
                poll.capability,
                dom.navigation_revision.get(),
                dom.ipc_epoch.get(),
                dom.frame_capability,
            );
            return Self::from((dom, responder));
        }
        if poll.acknowledged.is_some() && !FramePollAcknowledged::from((&poll, dom)).0 {
            return Self::from((dom, responder));
        }
        if let Some(sequence) = poll.failed {
            let failure = {
                let mut slot = dom.delivered_frame.borrow_mut();
                slot.as_mut()
                    .filter(|frame| frame.sequence == sequence)
                    .map(|frame| {
                        frame.failures = frame.failures.saturating_add(1);
                        (frame.revision, frame.failures, frame.requests.clone())
                    })
            };
            let Some((revision, failures, retry_requests)) = failure else {
                return Self::from((dom, responder));
            };
            if failures >= 3 {
                let _ = RestartedRendering::from(dom);
                (dom.lifecycle.0)(LifecycleUpdate::FrameFailed(revision));
                return Self::from(responder);
            }
            let mut requests = vec![QueuedDomRequest::from((&dom.requests, DomRequest::Remount))];
            requests.extend(retry_requests);
            requests.extend(TakenDomRequests::from(&dom.requests).0);
            let batch = {
                let _reactor = dom.reactor.enter();
                let _ = CancelledReads::from(dom);
                *dom.selection.borrow_mut() = EventSelection::default();
                let mut page = dom.page.borrow_mut();
                if let Some(instance) = dom.pending_instance.borrow_mut().take() {
                    let _ = DomRebound::from((&mut *page, instance));
                }
                let batch = Vec::<u8>::from(&mut *page);
                dom.mounted.set(true);
                drop(page);
                if dom.ready_requested.replace(false) {
                    (dom.lifecycle.0)(LifecycleUpdate::Ready(dom.navigation_revision.get()));
                }
                batch
            };
            let frame = PageFrame::from((requests, batch));
            (dom.lifecycle.0)(LifecycleUpdate::FramePending);
            return Self::from((dom, responder, frame, sequence, failures));
        }
        if let Some(stale) = dom.parked.borrow_mut().take() {
            let _ = Self::from((dom, stale));
        }
        if dom.delivered_frame.borrow().is_some() {
            return Self::from((dom, responder));
        }
        *dom.parked.borrow_mut() = Some(responder);
        (dom.lifecycle.0)(LifecycleUpdate::FramePending);
        Self::from(dom)
    }
}
