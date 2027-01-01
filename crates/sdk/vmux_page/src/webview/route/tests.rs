use super::*;

fn test_page() -> Page {
    Page {
        url: "vmux://layout/",
        component: || unreachable!(),
        ..Page::DEFAULT
    }
}

fn serves_document(url: &str, page: &Page) -> bool {
    let normalized = NormalizedWebViewUrl::from((url, page.document_url.unwrap_or(page.url))).0;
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
    let page = Page {
        url: "vmux://tools/lsp",
        component: || unreachable!(),
        ..Page::DEFAULT
    };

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
    let page = Page {
        url: "vmux://projects/",
        component: || unreachable!(),
        owns_subtree: true,
        ..Page::DEFAULT
    };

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
    let page = Page {
        url: "vmux://simulator/",
        component: || unreachable!(),
        owns_subtree: true,
        ..Page::DEFAULT
    };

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
        ..Page {
            url: "vmux://projects/",
            component: || unreachable!(),
            title: "Projects",
            ..Page::DEFAULT
        }
    };

    assert!(matches!(
        Route::try_from(("vmux://projects/assets/favicons/projects.svg", &page)),
        Ok(Route::Asset)
    ));
    assert!(Route::try_from(("vmux://projects/__events", &page)).is_err());
}

#[test]
fn the_layout_can_load_bookmark_favicons_from_other_vmux_hosts() {
    let page = Page {
        url: "vmux://layout/",
        component: || unreachable!(),
        ..Page::DEFAULT
    };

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
    let page = Page {
        url: "vmux://sessions/",
        component: || unreachable!(),
        ..Page::DEFAULT
    };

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
    let page = Page {
        url: "myapp://layout/",
        component: || unreachable!(),
        ..Page::DEFAULT
    };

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
    let page = Page {
        url: "vmux://sessions/",
        component: || unreachable!(),
        ..Page::DEFAULT
    };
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
        ..Page {
            url: "git://",
            component: || unreachable!(),
            ..Page::DEFAULT
        }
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
        NormalizedWebView2Url::from((
            "http://vmux.layout/",
            layout.document_url.unwrap_or(layout.url)
        ))
        .0,
        "vmux://layout/"
    );
    assert!(serves_document(
        &NormalizedWebView2Url::from((
            "http://vmux.layout/",
            layout.document_url.unwrap_or(layout.url)
        ))
        .0,
        &layout
    ));
    assert!(!serves_document(
        &NormalizedWebView2Url::from((
            "http://vmux.evil/",
            layout.document_url.unwrap_or(layout.url)
        ))
        .0,
        &layout
    ));
    assert!(!serves_document(
        &NormalizedWebView2Url::from((
            "http://evil.example/",
            layout.document_url.unwrap_or(layout.url)
        ))
        .0,
        &layout
    ));

    let git = Page {
        document_url: Some("git://git/"),
        ..Page {
            url: "git://",
            component: || unreachable!(),
            ..Page::DEFAULT
        }
    };
    assert_eq!(
        NormalizedWebView2Url::from(("http://git.git/", git.document_url.unwrap_or(git.url))).0,
        "git://git/"
    );
    assert!(serves_document(
        &NormalizedWebView2Url::from(("http://git.git/", git.document_url.unwrap_or(git.url))).0,
        &git
    ));
}
