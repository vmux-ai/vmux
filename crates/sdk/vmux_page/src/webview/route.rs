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
        let doc_url = page.document_url();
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
                    .document_url()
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
mod tests {
    use super::*;

    fn test_page() -> Page {
        Page::pane("vmux://layout/", || unreachable!())
    }

    fn serves_document(url: &str, page: &Page) -> bool {
        let normalized = NormalizedWebViewUrl::from((url, page.document_url())).0;
        matches!(
            Route::try_from((normalized.as_ref(), page)),
            Ok(Route::Document)
        )
    }

    #[test]
    fn ipc_source_must_be_the_current_vmux_document() {
        let page = test_page();

        assert!(serves_document("vmux://layout/", &page));
        assert!(serves_document("vmux://layout/?view=board#active", &page));
        assert!(!serves_document("vmux://layout/other", &page));
        assert!(!serves_document("https://example.com/", &page));
    }

    #[test]
    fn a_url_naming_no_path_asks_for_the_page_itself() {
        for url in [
            "vmux://layout",
            "vmux://layout/",
            "vmux://layout/index.html",
        ] {
            assert!(
                matches!(Route::from(url), Route::Document),
                "{url} should ask for the document"
            );
        }
    }

    #[test]
    fn a_nested_page_url_asks_for_its_document() {
        let page = Page::pane("vmux://tools/lsp", || unreachable!());

        assert!(matches!(
            Route::try_from(("vmux://tools/lsp", &page)),
            Ok(Route::Document)
        ));
        assert!(matches!(
            Route::try_from(("vmux://tools/lsp/asset.svg", &page)),
            Ok(Route::Asset)
        ));
    }

    #[test]
    fn a_subtree_url_asks_for_the_owning_page_document() {
        let page = Page::pane("vmux://projects/", || unreachable!()).owning_subtree();

        assert!(matches!(
            Route::try_from(("vmux://projects/github.com/mistralai/dashboard", &page)),
            Ok(Route::Document)
        ));
        assert!(serves_document(
            "vmux://projects/github.com/mistralai/dashboard",
            &page
        ));
        assert!(!serves_document("vmux://projects/assets/index.css", &page));
        assert!(matches!(
            Route::try_from(("vmux://projects/assets/index.css", &page)),
            Ok(Route::Asset)
        ));
    }

    #[test]
    fn a_subtree_page_keeps_reserved_endpoints_as_assets() {
        let page = Page::pane("vmux://simulator/", || unreachable!()).owning_subtree();

        assert!(matches!(
            Route::try_from((
                "vmux://simulator/__simulator-frame?port=58352&after=42",
                &page
            )),
            Ok(Route::Asset)
        ));
    }

    #[test]
    fn the_hosts_own_routes_are_not_mistaken_for_assets() {
        assert!(matches!(
            Route::from("vmux://layout/__events"),
            Route::Events
        ));
        assert!(matches!(
            Route::from("vmux://layout/__edits/"),
            Route::Edits
        ));
    }

    #[test]
    fn a_query_or_fragment_does_not_change_the_route() {
        assert!(matches!(
            Route::from("vmux://layout/__events?v=2"),
            Route::Events
        ));
        assert!(matches!(
            Route::from("vmux://layout/?tab=1"),
            Route::Document
        ));
    }

    #[test]
    fn anything_the_document_references_is_an_asset() {
        assert!(matches!(
            Route::from("vmux://layout/assets/index.css"),
            Route::Asset
        ));
    }

    #[test]
    fn a_page_served_from_another_host_can_load_its_own_favicon() {
        let page = Page {
            document_url: Some("vmux://files/"),
            ..Page::pane("vmux://projects/", || unreachable!()).titled("Projects")
        };

        assert!(matches!(
            Route::try_from(("vmux://projects/assets/favicons/projects.svg", &page)),
            Ok(Route::Asset)
        ));
        assert!(Route::try_from(("vmux://projects/__events", &page)).is_err());
    }

    #[test]
    fn the_layout_can_load_bookmark_favicons_from_other_vmux_hosts() {
        let page = Page::pane("vmux://layout/", || unreachable!());

        assert!(matches!(
            Route::try_from(("vmux://projects/assets/favicons/projects.svg", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from(("vmux://settings/assets/favicons/settings.svg", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from(("vmux://favicon/host/github.com.png", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from((
                "vmux://favicon/url/aHR0cHM6Ly9lbi53aWtpcGVkaWEub3JnL3N0YXRpYy9mYXZpY29uL3dpa2lwZWRpYS5pY28",
                &page
            )),
            Ok(Route::Asset)
        ));
        assert!(Route::try_from(("vmux://favicon/url/", &page)).is_err());
        assert!(Route::try_from(("vmux://favicon/url/bad/slash", &page)).is_err());
        assert!(Route::try_from(("vmux://favicon/host/localhost.png", &page)).is_err());
        assert!(Route::try_from(("vmux://favicon/host/a..b.com.png", &page)).is_err());
        assert!(Route::try_from(("vmux://projects/assets/index.css", &page)).is_err());
        assert!(Route::try_from(("vmux://projects/__events", &page)).is_err());
    }

    #[test]
    fn pages_can_load_validated_vmux_map_tiles_only() {
        let page = Page::pane("vmux://sessions/", || unreachable!());

        assert!(matches!(
            Route::try_from(("vmux://map/tiles/light/13/3888/3124.png", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from(("vmux://map/tiles/dark/0/0/0.png", &page)),
            Ok(Route::Asset)
        ));
        assert!(Route::try_from(("vmux://map/tiles/satellite/13/3888/3124.png", &page)).is_err());
        assert!(Route::try_from(("vmux://map/tiles/light/19/0/0.png", &page)).is_err());
        assert!(Route::try_from(("vmux://map/tiles/light/2/4/0.png", &page)).is_err());
        assert!(Route::try_from(("vmux://map/tiles/light/2/0/0.svg", &page)).is_err());
        assert!(Route::try_from(("vmux://map/other/file.png", &page)).is_err());
    }

    #[test]
    fn custom_app_scheme_serves_its_own_favicons_and_map_tiles_and_rejects_unregistered_schemes() {
        let page = Page::pane("myapp://layout/", || unreachable!());

        assert!(matches!(
            Route::try_from(("myapp://favicon/host/github.com.png", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from(("myapp://map/tiles/light/0/0/0.png", &page)),
            Ok(Route::Asset)
        ));
        assert!(Route::try_from(("https://favicon/host/github.com.png", &page)).is_err());
        assert!(Route::try_from(("evil://favicon/host/github.com.png", &page)).is_err());
        assert!(Route::try_from(("evil://map/tiles/light/0/0/0.png", &page)).is_err());
    }

    #[test]
    fn navigation_rejects_requests_from_the_previous_document() {
        let page = Page::pane("vmux://sessions/", || unreachable!());
        assert!(matches!(
            Route::try_from(("vmux://sessions/__edits", &page)),
            Ok(Route::Edits)
        ));
        assert!(Route::try_from(("vmux://start/__edits", &page)).is_err());
    }

    #[test]
    fn git_documents_assets_and_event_routes_share_the_git_origin() {
        let page = Page {
            document_url: Some("git://git/"),
            ..Page::pane("git://", || unreachable!())
        };
        assert!(serves_document("git://git/", &page));
        assert!(matches!(
            Route::try_from(("git://git/assets/index.css", &page)),
            Ok(Route::Asset)
        ));
        assert!(matches!(
            Route::try_from(("git://git/__events", &page)),
            Ok(Route::Events)
        ));
        assert!(matches!(
            Route::try_from(("git://git/__edits", &page)),
            Ok(Route::Edits)
        ));
        assert!(Route::try_from(("vmux://git/__events", &page)).is_err());
    }

    #[test]
    fn custom_scheme_query_and_fragment_without_slash_resolve_host() {
        let page = test_page();
        assert!(serves_document("vmux://layout?tab=1", &page));
        assert!(serves_document("vmux://layout#active", &page));
        assert!(!serves_document("vmux://evil@layout/", &page));
    }

    #[test]
    fn webview2_rewritten_custom_protocol_urls_normalize_for_their_page_scheme() {
        let layout = test_page();
        assert_eq!(
            NormalizedWebView2Url::from(("http://vmux.layout/", layout.document_url())).0,
            "vmux://layout/"
        );
        assert!(serves_document(
            &NormalizedWebView2Url::from(("http://vmux.layout/", layout.document_url())).0,
            &layout
        ));
        assert!(!serves_document(
            &NormalizedWebView2Url::from(("http://vmux.evil/", layout.document_url())).0,
            &layout
        ));
        assert!(!serves_document(
            &NormalizedWebView2Url::from(("http://evil.example/", layout.document_url())).0,
            &layout
        ));

        let git = Page {
            document_url: Some("git://git/"),
            ..Page::pane("git://", || unreachable!())
        };
        assert_eq!(
            NormalizedWebView2Url::from(("http://git.git/", git.document_url())).0,
            "git://git/"
        );
        assert!(serves_document(
            &NormalizedWebView2Url::from(("http://git.git/", git.document_url())).0,
            &git
        ));
    }
}
