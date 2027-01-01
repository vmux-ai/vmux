use std::cell::Cell;
use std::rc::Rc;
use std::task::Waker;

use tracing::{error, info, warn};

use crate::HistoryDirection;
use crate::page::Page;
use crate::platform::NormalizedWebViewUrl;
use crate::webview::embed::{LifecycleSink, LifecycleUpdate, Outbox};
use crate::webview::measurement::{Measured, PendingReads};
use crate::webview::route::Route;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use vmux_api::BinEvent;
use vmux_ui::transport::bin_ipc_envelope::BinIpcEnvelope;

enum PageReport<'a> {
    Console {
        level: &'a str,
        text: &'a str,
    },
    Measured {
        token: u64,
        measured: Option<Measured>,
    },
    Presented(u64),
    Link(&'a str),
    Title(&'a str),
    Favicon(&'a str),
    Interaction,
    History(HistoryDirection),
    Emitted(&'a str),
}

struct PageReportEnvelope<'a> {
    epoch: u64,
    revision: u64,
    payload: &'a str,
}

impl<'a> TryFrom<&'a str> for PageReportEnvelope<'a> {
    type Error = ();

    fn try_from(body: &'a str) -> Result<Self, Self::Error> {
        let (epoch, body) = body.split_once(':').ok_or(())?;
        let (revision, payload) = body.split_once(':').ok_or(())?;
        Ok(Self {
            epoch: epoch.parse().map_err(|_| ())?,
            revision: revision.parse().map_err(|_| ())?,
            payload,
        })
    }
}

impl<'a> From<&'a str> for PageReport<'a> {
    fn from(body: &'a str) -> Self {
        if let Some(rest) = body.strip_prefix("log:") {
            let (level, text) = rest.split_once(':').unwrap_or(("log", rest));
            return Self::Console { level, text };
        }
        if let Some(revision) = body
            .strip_prefix("presented:")
            .and_then(|value| value.parse().ok())
        {
            return Self::Presented(revision);
        }
        if let Some(rest) = body.strip_prefix("measured:")
            && let Some((token, values)) = rest.split_once(':')
            && let Ok(token) = token.parse()
        {
            let mut measured = [0.0; 4];
            let mut counted = 0;
            let mut valid = true;
            for value in values.split(',') {
                let Some(slot) = measured.get_mut(counted) else {
                    valid = false;
                    break;
                };
                let Ok(parsed) = value.parse() else {
                    valid = false;
                    break;
                };
                *slot = parsed;
                counted += 1;
            }
            return Self::Measured {
                token,
                measured: (valid && counted == measured.len()).then_some(measured),
            };
        }
        if let Some(href) = body.strip_prefix("link:") {
            return Self::Link(href);
        }
        if let Some(title) = body.strip_prefix("title:") {
            return Self::Title(title);
        }
        if let Some(href) = body.strip_prefix("favicon:") {
            return Self::Favicon(href);
        }
        if body == "interaction:" {
            return Self::Interaction;
        }
        if let Some(value) = body.strip_prefix("history:")
            && let Ok(direction) = HistoryDirection::try_from(value)
        {
            return Self::History(direction);
        }

        Self::Emitted(body)
    }
}

pub(crate) struct PageMessage {
    pub(crate) outbox: Outbox,
    pub(crate) page: Rc<Cell<&'static Page>>,
    pub(crate) navigation_revision: Rc<Cell<u64>>,
    pub(crate) ipc_epoch: Rc<Cell<u64>>,
    pub(crate) blocked: Rc<Cell<bool>>,
    pub(crate) reads: PendingReads,
    pub(crate) waker: Waker,
    pub(crate) lifecycle: LifecycleSink,
}

impl<'a> Extend<(&'a str, &'a str)> for &PageMessage {
    fn extend<T: IntoIterator<Item = (&'a str, &'a str)>>(&mut self, iter: T) {
        for (source, body) in iter {
            let page = self.page.get();
            let normalized =
                NormalizedWebViewUrl::from((source, page.document_url.unwrap_or(page.url))).0;
            let Ok(Route::Document) = Route::try_from((normalized.as_ref(), page)) else {
                continue;
            };
            let (epoch, revision) = (self.ipc_epoch.get(), self.navigation_revision.get());
            let Ok(envelope) = PageReportEnvelope::try_from(body) else {
                continue;
            };
            if envelope.epoch != epoch || envelope.revision != revision {
                continue;
            }
            let report = PageReport::from(envelope.payload);
            let allowed_when_blocked = matches!(
                &report,
                PageReport::Console { .. }
                    | PageReport::Measured { .. }
                    | PageReport::Presented(_)
                    | PageReport::Title(_)
                    | PageReport::Favicon(_)
                    | PageReport::Emitted(_)
            );
            if self.blocked.get() && !allowed_when_blocked {
                continue;
            }
            match report {
                PageReport::Console { level, text } => {
                    if let Some(handler) = &self.outbox.on_console {
                        handler(level, text);
                    }
                    let name = page.url;
                    match level {
                        "error" | "reject" => error!("{name}: {text}"),
                        "warn" => warn!("{name}: {text}"),
                        _ => info!("{name}: {text}"),
                    }
                }
                PageReport::Measured { token, measured } => {
                    (&self.reads).extend([(token, measured)]);
                    self.waker.wake_by_ref();
                }
                PageReport::Presented(presented) => {
                    if presented == revision {
                        (self.lifecycle.0)(LifecycleUpdate::FramePainted(presented));
                        self.waker.wake_by_ref();
                    }
                }
                PageReport::Link(href) => warn!(
                    "{}: no link is followed from a page hosted here, {href} went nowhere",
                    page.url
                ),
                PageReport::Title(title) => {
                    if let Some(f) = self.outbox.on_title.as_ref().filter(|_| page.reports_title) {
                        f(title);
                    }
                }
                PageReport::Favicon(href) => {
                    if let Some(f) = self.outbox.on_favicon.as_ref().filter(|_| page.favicon) {
                        f(href);
                    }
                }
                PageReport::Interaction => (self.lifecycle.0)(LifecycleUpdate::PageInteracted),
                PageReport::History(direction) => {
                    (self.lifecycle.0)(LifecycleUpdate::HistoryRequested(direction))
                }
                PageReport::Emitted(payload) => {
                    let Ok(bytes) = STANDARD.decode(payload).inspect_err(|error| {
                        error!("vmux_page: ipc payload was not base64: {error}")
                    }) else {
                        continue;
                    };
                    let Ok(bin) = BinIpcEnvelope::try_from(bytes.as_slice()) else {
                        error!(
                            "vmux_page: ipc payload was not a bin ipc envelope, {} bytes",
                            bytes.len()
                        );
                        continue;
                    };
                    let (id, bytes) = <(String, Vec<u8>)>::from(bin);
                    if self.blocked.get() && id != vmux_api::PageReady::id() {
                        continue;
                    }
                    if (self.outbox.send)(&id, &bytes, revision, epoch).is_err() {
                        error!("vmux_page: the host outbox is closed");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webview::measurement::Measurement;
    use dioxus::prelude::*;
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    #[derive(Default)]
    struct RecordedOutbox {
        events: RefCell<Vec<String>>,
        titles: RefCell<Vec<String>>,
        favicons: RefCell<Vec<String>>,
    }

    fn recorded_outbox() -> (Outbox, Rc<RecordedOutbox>) {
        let recorded = Rc::new(RecordedOutbox::default());
        let for_send = recorded.clone();
        let for_title = recorded.clone();
        let for_favicon = recorded.clone();
        let outbox = Outbox {
            send: Rc::new(move |id, _, _, _| {
                for_send.events.borrow_mut().push(id.to_string());
                Ok(())
            }),
            on_page: None,
            on_title: Some(Rc::new(move |title| {
                for_title.titles.borrow_mut().push(title.to_string());
            })),
            on_favicon: Some(Rc::new(move |url| {
                for_favicon.favicons.borrow_mut().push(url.to_string());
            })),
            on_console: None,
        };
        (outbox, recorded)
    }

    fn history_probe() -> (LifecycleSink, Rc<RefCell<Vec<LifecycleUpdate>>>) {
        let updates = Rc::new(RefCell::new(Vec::new()));
        let sink_updates = updates.clone();
        let sink = LifecycleSink(Rc::new(move |update| {
            sink_updates.borrow_mut().push(update);
        }));
        (sink, updates)
    }

    #[component]
    fn TestPage() -> Element {
        rsx! {}
    }

    static TEST_PAGE: Page = Page {
        url: "vmux://test/",
        component: TestPage,
        ..Page::DEFAULT
    };
    static SESSION_PAGE: Page = Page {
        reports_title: false,
        document_url: Some("vmux://start/"),
        favicon: false,
        ..Page {
            url: "vmux://sessions/",
            component: TestPage,
            ..Page::DEFAULT
        }
    };

    fn emitted(id: &str) -> String {
        let envelope = BinIpcEnvelope::from((id, [].as_slice()));
        let payload = STANDARD.encode(envelope.as_ref());
        format!("1:1:{payload}")
    }

    fn described(body: &str) -> String {
        match PageReport::from(body) {
            PageReport::Console { level, text } => format!("console {level} {text}"),
            PageReport::Measured { token, measured } => match measured {
                Some([a, b, c, d]) => format!("measured {token} {a},{b},{c},{d}"),
                None => format!("measured {token} gone"),
            },
            PageReport::Link(href) => format!("link {href}"),
            PageReport::Title(title) => format!("title {title}"),
            PageReport::Favicon(href) => format!("favicon {href}"),
            PageReport::Interaction => "interaction".to_string(),
            PageReport::History(direction) => format!("history {direction:?}"),
            PageReport::Emitted(payload) => format!("emitted {payload}"),
            PageReport::Presented(revision) => format!("presented {revision}"),
        }
    }

    #[test]
    fn each_report_decodes_from_the_string_the_shim_posts() {
        let decoded: Vec<String> = [
            "log:warn:something",
            "log:error:at line 3: boom",
            "measured:7:1,2,3,4",
            "measured:9:",
            "measured:9:1,2",
            "link:https://example.com/a:b",
            "title:Session 42",
            "favicon:vmux://history/assets/favicons/history.svg",
            "interaction:",
            "AAAA",
        ]
        .iter()
        .map(|body| described(body))
        .collect();

        assert_eq!(
            decoded,
            [
                "console warn something",
                "console error at line 3: boom",
                "measured 7 1,2,3,4",
                "measured 9 gone",
                "measured 9 gone",
                "link https://example.com/a:b",
                "title Session 42",
                "favicon vmux://history/assets/favicons/history.svg",
                "interaction",
                "emitted AAAA",
            ]
        );
    }

    fn envelope_payload(body: &str, current_revision: u64, current_epoch: u64) -> Option<&str> {
        let envelope = PageReportEnvelope::try_from(body).ok()?;
        (envelope.epoch == current_epoch && envelope.revision == current_revision)
            .then_some(envelope.payload)
    }

    #[test]
    fn reports_only_reach_the_navigation_that_created_them() {
        assert_eq!(envelope_payload("3:7:AAAA", 7, 3), Some("AAAA"));
        assert_eq!(envelope_payload("3:6:AAAA", 7, 3), None);
        assert_eq!(envelope_payload("2:7:AAAA", 7, 3), None);
        assert_eq!(envelope_payload("AAAA", 7, 3), None);
    }

    #[test]
    fn a_history_gesture_requires_the_current_document_and_interaction_epoch() {
        let (lifecycle, updates) = history_probe();
        let (outbox, _) = recorded_outbox();
        let blocked = Rc::new(Cell::new(false));
        let message = PageMessage {
            page: Rc::new(Cell::new(&TEST_PAGE)),
            outbox,
            navigation_revision: Rc::new(Cell::new(7)),
            ipc_epoch: Rc::new(Cell::new(3)),
            blocked: blocked.clone(),
            reads: PendingReads::from(lifecycle.clone()),
            waker: Waker::noop().clone(),
            lifecycle,
        };
        (&message).extend([
            ("https://example.com/", "3:7:history:back"),
            ("vmux://test/", "3:6:history:back"),
            ("vmux://test/", "2:7:history:back"),
            ("vmux://test/", "3:7:history:reload"),
            ("vmux://test/", "3:7:history:back"),
        ]);
        blocked.set(true);
        (&message).extend([("vmux://test/", "3:7:history:forward")]);
        blocked.set(false);
        (&message).extend([("vmux://test/", "3:7:history:forward")]);
        assert_eq!(
            *updates.borrow(),
            [
                LifecycleUpdate::HistoryRequested(HistoryDirection::Back),
                LifecycleUpdate::HistoryRequested(HistoryDirection::Forward),
            ],
        );
    }

    #[test]
    fn a_shared_document_cannot_replace_the_sessions_host_metadata() {
        let (outbox, recorded) = recorded_outbox();
        let lifecycle = LifecycleSink::default();
        let message = PageMessage {
            page: Rc::new(Cell::new(&SESSION_PAGE)),
            outbox,
            navigation_revision: Rc::new(Cell::new(1)),
            ipc_epoch: Rc::new(Cell::new(1)),
            blocked: Rc::new(Cell::new(false)),
            reads: PendingReads::from(lifecycle.clone()),
            waker: Waker::noop().clone(),
            lifecycle,
        };
        (&message).extend([
            ("vmux://start/", "1:1:title:Start"),
            ("vmux://start/", "1:1:favicon:vmux://start/favicon.svg"),
        ]);
        assert!(recorded.titles.borrow().is_empty());
        assert!(recorded.favicons.borrow().is_empty());
    }

    #[test]
    fn blocked_page_keeps_its_ready_handshake_and_rejects_other_events() {
        let (outbox, recorded) = recorded_outbox();
        let blocked = Rc::new(Cell::new(true));
        let lifecycle = LifecycleSink::default();
        let reads = PendingReads::from(lifecycle.clone());
        let mut measurement = Measurement::from((&reads, true));
        let token = measurement.token;
        let message = PageMessage {
            page: Rc::new(Cell::new(&TEST_PAGE)),
            outbox,
            navigation_revision: Rc::new(Cell::new(1)),
            ipc_epoch: Rc::new(Cell::new(1)),
            blocked: blocked.clone(),
            reads,
            waker: Waker::noop().clone(),
            lifecycle,
        };

        let action = emitted("action@1");
        let ready = emitted(vmux_api::PageReady::id());
        let measured = format!("1:1:measured:{token}:1,2,3,4");
        (&message).extend([
            ("vmux://test/", action.as_str()),
            ("vmux://test/", ready.as_str()),
            ("vmux://test/", measured.as_str()),
            ("vmux://test/", "1:1:title:Current session"),
            ("vmux://test/", "1:1:favicon:vmux://test/favicon.svg"),
        ]);
        blocked.set(false);
        (&message).extend([("vmux://test/", action.as_str())]);

        assert_eq!(
            recorded.events.borrow().as_slice(),
            [
                vmux_api::PageReady::id().to_string(),
                "action@1".to_string()
            ]
        );
        assert_eq!(recorded.titles.borrow().as_slice(), ["Current session"]);
        assert_eq!(
            recorded.favicons.borrow().as_slice(),
            ["vmux://test/favicon.svg"]
        );
        assert!(matches!(
            Pin::new(&mut measurement).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Ok([1.0, 2.0, 3.0, 4.0]))
        ));
    }

    #[test]
    fn reports_from_another_document_or_epoch_are_rejected() {
        let (outbox, recorded) = recorded_outbox();
        let lifecycle = LifecycleSink::default();
        let message = PageMessage {
            page: Rc::new(Cell::new(&TEST_PAGE)),
            outbox,
            navigation_revision: Rc::new(Cell::new(1)),
            ipc_epoch: Rc::new(Cell::new(2)),
            blocked: Rc::new(Cell::new(false)),
            reads: PendingReads::from(lifecycle.clone()),
            waker: Waker::noop().clone(),
            lifecycle,
        };

        let action = emitted("action@1");
        (&message).extend([
            ("https://example.com/", action.as_str()),
            ("vmux://test/", action.as_str()),
        ]);

        assert!(recorded.events.borrow().is_empty());
    }
}
