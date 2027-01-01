use std::cell::Cell;
use std::rc::Rc;

use wry::http::{Request, Response};

use crate::EventOutcome;
use crate::page::{Page, PageShell};
#[cfg(test)]
use crate::platform::{NormalizedWebView2Url, NormalizedWebViewUrl};
use crate::webview::Appearance;
use crate::webview::dom::{DeferredEvent, Dom, EventAdmission, FrameResponse};
use crate::webview::embed::{AssetReply, Assets};
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::InitialFrame;

pub(crate) struct PageRoutes {
    pub(crate) page: Rc<Cell<&'static Page>>,
    pub(crate) appearance: Rc<Cell<Appearance>>,
    pub(crate) dom: Dom,
    pub(crate) assets: Assets,
}

impl Extend<(Request<Vec<u8>>, wry::RequestAsyncResponder)> for &PageRoutes {
    fn extend<T: IntoIterator<Item = (Request<Vec<u8>>, wry::RequestAsyncResponder)>>(
        &mut self,
        iter: T,
    ) {
        for (request, responder) in iter {
            let url = request.uri().to_string();
            let page = self.page.get();
            let Ok(route) = Route::try_from((url.as_str(), page)) else {
                responder.respond(
                    Response::builder()
                        .status(404)
                        .body(Vec::new())
                        .unwrap_or_else(|_| Response::new(Vec::new())),
                );
                continue;
            };
            match route {
                Route::Events => {
                    let headers = request.headers();
                    let selection = EventSelection::from(headers);
                    let outcome = match EventAdmission::from((&self.dom, headers)) {
                        EventAdmission::Accepted(event) => {
                            let outcome = EventOutcome::from((&self.dom, event, selection));
                            let _ = FrameResponse::from(&self.dom);
                            outcome
                        }
                        EventAdmission::Deferred(event) => {
                            self.dom
                                .deferred_events
                                .borrow_mut()
                                .extend([DeferredEvent {
                                    revision: self.dom.navigation_revision.get(),
                                    epoch: self.dom.ipc_epoch.get(),
                                    event,
                                    selection,
                                }]);
                            EventOutcome::default()
                        }
                        EventAdmission::Refused => EventOutcome::from((true, true)),
                        EventAdmission::Invalid => EventOutcome::default(),
                    };
                    let _ = FrameResponse::from((responder, Vec::<u8>::from(outcome)));
                }
                Route::Edits => {
                    let _ = FrameResponse::from((&self.dom, &request, responder));
                }
                Route::Document => responder.respond(Response::from(PageShell {
                    page,
                    appearance: self.appearance.get(),
                    initial_frame: Some(InitialFrame::from(&self.dom)),
                })),
                Route::Asset => (self.assets.0)(&url, AssetReply::from(responder)),
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Route {
    Events,
    Edits,
    Document,
    Asset,
}

impl TryFrom<(&str, &Page)> for Route {
    type Error = ();

    fn try_from((url, page): (&str, &Page)) -> Result<Self, Self::Error> {
        let host_of: fn(&str) -> &str = |raw| {
            let after_scheme = raw.split_once("://").map(|(_, rest)| rest).unwrap_or(raw);
            after_scheme
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
        };
        let path_of: fn(&str) -> &str = |raw| {
            let after_scheme = raw.split_once("://").map(|(_, rest)| rest).unwrap_or(raw);
            let path = after_scheme.split(['?', '#']).next().unwrap_or("");
            let after_host = path.split_once('/').map(|(_, rest)| rest).unwrap_or("");
            after_host.trim_end_matches('/')
        };
        let belongs_to = |request: &str, document: &str| {
            let (Some((req_scheme, _)), Some((doc_scheme, _))) =
                (request.split_once("://"), document.split_once("://"))
            else {
                return false;
            };
            let req_host = host_of(request);
            let doc_host = host_of(document);
            !req_host.is_empty()
                && !req_host.contains('@')
                && !doc_host.contains('@')
                && req_scheme.eq_ignore_ascii_case(doc_scheme)
                && req_host.eq_ignore_ascii_case(doc_host)
        };
        let doc_url = page.document_url.unwrap_or(page.url);
        let req_path = path_of(url);
        let route = if belongs_to(url, doc_url) && req_path == path_of(doc_url) {
            Self::Document
        } else {
            let candidate = Self::from(url);
            if page.owns_subtree
                && (belongs_to(url, page.url) || belongs_to(url, doc_url))
                && !matches!(candidate, Self::Events | Self::Edits)
                && !req_path.starts_with("assets/")
                && !req_path.starts_with("__")
            {
                Self::Document
            } else {
                candidate
            }
        };
        let served = belongs_to(url, doc_url)
            || (matches!(route, Self::Asset)
                && (belongs_to(url, page.url)
                    || Self::try_from(VmuxAssetRoute(url, page)).is_ok()));
        if served { Ok(route) } else { Err(()) }
    }
}

struct VmuxAssetRoute<'a>(&'a str, &'a Page);

impl TryFrom<VmuxAssetRoute<'_>> for Route {
    type Error = ();

    fn try_from(VmuxAssetRoute(url, page): VmuxAssetRoute<'_>) -> Result<Self, Self::Error> {
        let Some((scheme, after_scheme)) = url.split_once("://") else {
            return Err(());
        };
        let scheme_allowed = !scheme.is_empty()
            && (scheme.eq_ignore_ascii_case("vmux")
                || scheme.eq_ignore_ascii_case("git")
                || page
                    .document_url
                    .unwrap_or(page.url)
                    .split_once("://")
                    .is_some_and(|(doc, _)| {
                        !matches!(doc, "http" | "https") && scheme.eq_ignore_ascii_case(doc)
                    }));
        if !scheme_allowed {
            return Err(());
        }
        let host = after_scheme
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        let path_part = after_scheme.split(['?', '#']).next().unwrap_or("");
        let path = path_part
            .split_once('/')
            .map(|(_, rest)| rest)
            .unwrap_or("")
            .trim_end_matches('/');
        if path.starts_with("assets/favicons/") {
            return Ok(Self::Asset);
        }
        if host.eq_ignore_ascii_case("favicon") {
            if let Some(encoded) = path.strip_prefix("url/") {
                if !encoded.is_empty()
                    && encoded.len() <= 2736
                    && encoded
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    return Ok(Self::Asset);
                }
                return Err(());
            }
            if let Some(host_part) = path
                .strip_prefix("host/")
                .and_then(|rest| rest.strip_suffix(".png"))
                && !host_part.is_empty()
                && host_part.len() <= 253
                && host_part.contains('.')
                && !host_part.contains("..")
                && !host_part.starts_with('.')
                && !host_part.ends_with('.')
                && host_part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
            {
                return Ok(Self::Asset);
            }
            return Err(());
        }
        if host.eq_ignore_ascii_case("map") {
            let mut parts = path.split('/');
            if let (Some("tiles"), Some(theme), Some(z_str), Some(x_str), Some(y_png), None) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) && matches!(theme, "light" | "dark")
                && let Some(y_str) = y_png.strip_suffix(".png")
                && let (Ok(z), Ok(x), Ok(y)) = (
                    z_str.parse::<u8>(),
                    x_str.parse::<u32>(),
                    y_str.parse::<u32>(),
                )
                && z <= 18
                && x < (1u32 << z)
                && y < (1u32 << z)
            {
                return Ok(Self::Asset);
            }
        }
        Err(())
    }
}

impl From<&str> for Route {
    fn from(url: &str) -> Self {
        let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
        let path = after_scheme.split(['?', '#']).next().unwrap_or("");
        let after_host = path.split_once('/').map(|(_, rest)| rest).unwrap_or("");
        match after_host.trim_end_matches('/') {
            "__events" => Self::Events,
            "__edits" => Self::Edits,
            "" | "index.html" => Self::Document,
            _ => Self::Asset,
        }
    }
}

#[cfg(test)]
mod tests;
