use std::cell::Cell;
use std::rc::Rc;

use crate::page::{Page, PageShell};
use crate::webview::embed::{AssetReply, Assets};
use crate::webview::{Appearance, dom::Dom};

pub(crate) struct PageRoutes {
    page: Rc<Cell<&'static Page>>,
    appearance: Rc<Cell<Appearance>>,
    dom: Dom,
    assets: Rc<dyn Assets>,
}

impl PageRoutes {
    pub(crate) fn custom_schemes(page: &Page) -> Vec<&'static str> {
        let mut schemes = vec!["vmux", "git"];
        if let Some((scheme, _)) = page.document_url().split_once("://")
            && !matches!(scheme, "vmux" | "git" | "http" | "https")
        {
            schemes.push(scheme);
        }
        schemes
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn normalize_webview2_url<'a>(
        url: &'a str,
        page: &Page,
    ) -> std::borrow::Cow<'a, str> {
        let Some((doc_scheme, _)) = page.document_url().split_once("://") else {
            return std::borrow::Cow::Borrowed(url);
        };
        if doc_scheme.eq_ignore_ascii_case("http") || doc_scheme.eq_ignore_ascii_case("https") {
            return std::borrow::Cow::Borrowed(url);
        }
        let rest = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"));
        let Some(rest) = rest else {
            return std::borrow::Cow::Borrowed(url);
        };
        let Some(prefix) = rest.get(..doc_scheme.len()) else {
            return std::borrow::Cow::Borrowed(url);
        };
        if !prefix.eq_ignore_ascii_case(doc_scheme) {
            return std::borrow::Cow::Borrowed(url);
        }
        let Some(after_dot) = rest
            .get(doc_scheme.len()..)
            .and_then(|s| s.strip_prefix('.'))
        else {
            return std::borrow::Cow::Borrowed(url);
        };
        std::borrow::Cow::Owned(format!("{doc_scheme}://{after_dot}"))
    }

    pub(crate) fn platform_document_url(page: &Page) -> String {
        #[cfg(target_os = "windows")]
        if let Some((scheme, rest)) = page.document_url().split_once("://")
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
        {
            return format!("http://{scheme}.{rest}");
        }
        page.document_url().to_string()
    }

    pub(crate) fn serves_document(url: &str, page: &Page) -> bool {
        #[cfg(target_os = "windows")]
        let normalized = Self::normalize_webview2_url(url, page);
        #[cfg(target_os = "windows")]
        let url = normalized.as_ref();
        let route = Route::for_page(url, page);
        matches!(route, Route::Document) && route.is_served_by(url, page)
    }

    pub(crate) fn new(
        page: Rc<Cell<&'static Page>>,
        appearance: Rc<Cell<Appearance>>,
        dom: Dom,
        assets: Rc<dyn Assets>,
    ) -> Self {
        Self {
            page,
            appearance,
            dom,
            assets,
        }
    }

    pub(crate) fn serve(
        &self,
        request: wry::http::Request<Vec<u8>>,
        responder: wry::RequestAsyncResponder,
    ) {
        let url = request.uri().to_string();
        let page = self.page.get();
        let route = Route::for_page(&url, page);
        if !route.is_served_by(&url, page) {
            responder.respond(
                wry::http::Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_else(|_| wry::http::Response::new(Vec::new())),
            );
            return;
        }
        match route {
            Route::Events => self.dom.answer_event(&request, responder),
            Route::Edits => self.dom.serve_edits(&request, responder),
            Route::Document => responder.respond(
                PageShell(page).render(self.appearance.get(), Some(self.dom.initial_frame())),
            ),
            Route::Asset => self.assets.fetch(&url, AssetReply::from(responder)),
        }
    }
}

#[derive(Clone, Copy)]
enum Route {
    Events,
    Edits,
    Document,
    Asset,
}

impl Route {
    fn is_exact_document(url: &str, page: &Page) -> bool {
        Self::belongs_to(url, page.document_url())
            && Self::path_of(url) == Self::path_of(page.document_url())
    }

    fn for_page(url: &str, page: &Page) -> Self {
        if Self::is_exact_document(url, page) {
            return Self::Document;
        }
        let route = Self::from(url);
        let path = Self::path_of(url);
        if page.owns_subtree
            && (Self::belongs_to(url, page.url) || Self::belongs_to(url, page.document_url()))
            && !matches!(route, Self::Events | Self::Edits)
            && !path.starts_with("assets/")
            && !path.starts_with("__")
        {
            return Self::Document;
        }
        route
    }

    fn is_served_by(self, request: &str, page: &Page) -> bool {
        if Self::belongs_to(request, page.document_url()) {
            return true;
        }
        matches!(self, Self::Asset)
            && (Self::belongs_to(request, page.url)
                || VmuxAssetRoute(request).is_favicon()
                || VmuxAssetRoute(request).is_map_tile())
    }

    fn belongs_to(request: &str, document: &str) -> bool {
        let (Some((req_scheme, _)), Some((doc_scheme, _))) =
            (request.split_once("://"), document.split_once("://"))
        else {
            return false;
        };
        let req_host = Self::host_of(request);
        let doc_host = Self::host_of(document);
        !req_host.is_empty()
            && !req_host.contains('@')
            && !doc_host.contains('@')
            && req_scheme.eq_ignore_ascii_case(doc_scheme)
            && req_host.eq_ignore_ascii_case(doc_host)
    }

    fn host_of(url: &str) -> &str {
        let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
        after_scheme
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
    }

    fn path_of(url: &str) -> &str {
        let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
        let path = after_scheme.split(['?', '#']).next().unwrap_or("");
        let after_host = path.split_once('/').map(|(_, rest)| rest).unwrap_or("");

        after_host.trim_end_matches('/')
    }
}

struct VmuxAssetRoute<'a>(&'a str);

impl VmuxAssetRoute<'_> {
    fn is_favicon(&self) -> bool {
        if !self.0.starts_with("vmux://") {
            return false;
        }
        let path = Route::path_of(self.0);
        if path.starts_with("assets/favicons/") {
            return true;
        }
        if !Route::host_of(self.0).eq_ignore_ascii_case("favicon") {
            return false;
        }
        if let Some(encoded) = path.strip_prefix("url/") {
            return !encoded.is_empty()
                && encoded.len() <= 2736
                && encoded
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        }
        let Some(rest) = path.strip_prefix("host/") else {
            return false;
        };
        let Some(host) = rest.strip_suffix(".png") else {
            return false;
        };
        !host.is_empty()
            && host.len() <= 253
            && host.contains('.')
            && !host.contains("..")
            && !host.starts_with('.')
            && !host.ends_with('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    }

    fn is_map_tile(&self) -> bool {
        if !self.0.starts_with("vmux://") || !Route::host_of(self.0).eq_ignore_ascii_case("map") {
            return false;
        }
        let mut parts = Route::path_of(self.0).split('/');
        let (Some("tiles"), Some(theme), Some(z_str), Some(x_str), Some(y_png), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return false;
        };
        if !matches!(theme, "light" | "dark") {
            return false;
        }
        let Some(y_str) = y_png.strip_suffix(".png") else {
            return false;
        };
        let (Ok(z), Ok(x), Ok(y)) = (
            z_str.parse::<u8>(),
            x_str.parse::<u32>(),
            y_str.parse::<u32>(),
        ) else {
            return false;
        };
        z <= 18 && x < (1u32 << z) && y < (1u32 << z)
    }
}

impl From<&str> for Route {
    fn from(url: &str) -> Self {
        match Self::path_of(url) {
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

    #[test]
    fn ipc_source_must_be_the_current_vmux_document() {
        let page = test_page();

        assert!(PageRoutes::serves_document("vmux://layout/", &page));
        assert!(PageRoutes::serves_document(
            "vmux://layout/?view=board#active",
            &page
        ));
        assert!(!PageRoutes::serves_document("vmux://layout/other", &page));
        assert!(!PageRoutes::serves_document("https://example.com/", &page));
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
            Route::for_page("vmux://tools/lsp", &page),
            Route::Document
        ));
        assert!(matches!(
            Route::for_page("vmux://tools/lsp/asset.svg", &page),
            Route::Asset
        ));
    }

    #[test]
    fn a_subtree_url_asks_for_the_owning_page_document() {
        let page = Page::pane("vmux://projects/", || unreachable!()).owning_subtree();

        assert!(matches!(
            Route::for_page("vmux://projects/github.com/mistralai/dashboard", &page),
            Route::Document
        ));
        assert!(PageRoutes::serves_document(
            "vmux://projects/github.com/mistralai/dashboard",
            &page
        ));
        assert!(!PageRoutes::serves_document(
            "vmux://projects/assets/index.css",
            &page
        ));
        assert!(matches!(
            Route::for_page("vmux://projects/assets/index.css", &page),
            Route::Asset
        ));
    }

    #[test]
    fn a_subtree_page_keeps_reserved_endpoints_as_assets() {
        let page = Page::pane("vmux://simulator/", || unreachable!()).owning_subtree();

        assert!(matches!(
            Route::for_page(
                "vmux://simulator/__simulator-frame?port=58352&after=42",
                &page
            ),
            Route::Asset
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
        let page = Page::pane("vmux://projects/", || unreachable!())
            .titled("Projects")
            .served_from("vmux://files/");

        assert!(Route::Asset.is_served_by("vmux://projects/assets/favicons/projects.svg", &page));
        assert!(!Route::Events.is_served_by("vmux://projects/__events", &page));
    }

    #[test]
    fn the_layout_can_load_bookmark_favicons_from_other_vmux_hosts() {
        let page = Page::pane("vmux://layout/", || unreachable!());

        assert!(Route::Asset.is_served_by("vmux://projects/assets/favicons/projects.svg", &page));
        assert!(Route::Asset.is_served_by("vmux://settings/assets/favicons/settings.svg", &page));
        assert!(Route::Asset.is_served_by("vmux://favicon/host/github.com.png", &page));
        assert!(Route::Asset.is_served_by(
            "vmux://favicon/url/aHR0cHM6Ly9lbi53aWtpcGVkaWEub3JnL3N0YXRpYy9mYXZpY29uL3dpa2lwZWRpYS5pY28",
            &page
        ));
        assert!(!Route::Asset.is_served_by("vmux://favicon/url/", &page));
        assert!(!Route::Asset.is_served_by("vmux://favicon/url/bad/slash", &page));
        assert!(!Route::Asset.is_served_by("vmux://favicon/host/localhost.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://favicon/host/a..b.com.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://projects/assets/index.css", &page));
        assert!(!Route::Events.is_served_by("vmux://projects/__events", &page));
    }

    #[test]
    fn pages_can_load_validated_vmux_map_tiles_only() {
        let page = Page::pane("vmux://sessions/", || unreachable!());

        assert!(Route::Asset.is_served_by("vmux://map/tiles/light/13/3888/3124.png", &page));
        assert!(Route::Asset.is_served_by("vmux://map/tiles/dark/0/0/0.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://map/tiles/satellite/13/3888/3124.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://map/tiles/light/19/0/0.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://map/tiles/light/2/4/0.png", &page));
        assert!(!Route::Asset.is_served_by("vmux://map/tiles/light/2/0/0.svg", &page));
        assert!(!Route::Asset.is_served_by("vmux://map/other/file.png", &page));
    }

    #[test]
    fn navigation_rejects_requests_from_the_previous_document() {
        assert!(Route::belongs_to(
            "vmux://sessions/__edits",
            "vmux://sessions/"
        ));
        assert!(!Route::belongs_to(
            "vmux://start/__edits",
            "vmux://sessions/"
        ));
    }

    #[test]
    fn git_documents_assets_and_event_routes_share_the_git_origin() {
        let page = Page::pane("git://", || unreachable!()).served_from("git://git/");
        assert!(PageRoutes::serves_document("git://git/", &page));
        assert!(matches!(
            Route::for_page("git://git/assets/index.css", &page),
            Route::Asset
        ));
        assert!(Route::Events.is_served_by("git://git/__events", &page));
        assert!(Route::Edits.is_served_by("git://git/__edits", &page));
        assert!(!Route::Events.is_served_by("vmux://git/__events", &page));
    }

    #[test]
    fn custom_scheme_query_and_fragment_without_slash_resolve_host() {
        let page = test_page();
        assert_eq!(Route::host_of("vmux://layout?tab=1"), "layout");
        assert_eq!(Route::host_of("vmux://layout#active"), "layout");
        assert!(PageRoutes::serves_document("vmux://layout?tab=1", &page));
        assert!(PageRoutes::serves_document("vmux://layout#active", &page));
        assert!(!PageRoutes::serves_document("vmux://evil@layout/", &page));
    }

    #[test]
    fn webview2_rewritten_custom_protocol_urls_normalize_for_their_page_scheme() {
        let layout = test_page();
        assert_eq!(
            PageRoutes::normalize_webview2_url("http://vmux.layout/", &layout),
            "vmux://layout/"
        );
        assert!(PageRoutes::serves_document(
            &PageRoutes::normalize_webview2_url("http://vmux.layout/", &layout),
            &layout
        ));
        assert!(!PageRoutes::serves_document(
            &PageRoutes::normalize_webview2_url("http://vmux.evil/", &layout),
            &layout
        ));
        assert!(!PageRoutes::serves_document(
            &PageRoutes::normalize_webview2_url("http://evil.example/", &layout),
            &layout
        ));

        let git = Page::pane("git://", || unreachable!()).served_from("git://git/");
        assert_eq!(
            PageRoutes::normalize_webview2_url("http://git.git/", &git),
            "git://git/"
        );
        assert!(PageRoutes::serves_document(
            &PageRoutes::normalize_webview2_url("http://git.git/", &git),
            &git
        ));
    }
}
