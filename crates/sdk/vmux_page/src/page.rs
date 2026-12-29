use std::ptr;

#[cfg(native_webview)]
use vmux_ui::favicon::FaviconSource;
#[cfg(native_webview)]
use wry::http::Response;

#[cfg(native_webview)]
use crate::platform::PlatformDocumentUrl;

pub struct Page {
    pub url: &'static str,
    pub document_url: Option<&'static str>,
    pub title: &'static str,
    pub reports_title: bool,
    pub favicon: bool,
    pub component: crate::PageComponent,
    pub dom_group: Option<&'static str>,
    pub root_id: &'static str,
    pub root_class: &'static str,
    pub stylesheet: &'static str,
    pub html_attributes: &'static str,
    pub body_class: &'static str,
    pub transparent: bool,
    pub owns_subtree: bool,
    pub permissions: &'static [&'static str],
    pub contract: Option<fn(&mut bevy_app::App)>,
}

impl Page {
    pub fn answers_for(&self, url: &str) -> bool {
        vmux_api::RoutePattern::new(self.url, self.owns_subtree).matches(url)
            || vmux_api::RoutePattern::new(self.document_url(), self.owns_subtree).matches(url)
    }

    pub fn preserves_dom_for(&self, next: &Self) -> bool {
        ptr::eq(self, next)
            || (self.document_url() == next.document_url()
                && self.dom_group.is_some()
                && self.dom_group == next.dom_group)
    }

    pub const fn document_url(&self) -> &'static str {
        match self.document_url {
            Some(url) => url,
            None => self.url,
        }
    }

    pub const fn page_permissions(&self) -> vmux_api::UiEventPermissions {
        vmux_api::UiEventPermissions {
            url: self.url,
            owns_subtree: self.owns_subtree,
            permissions: self.permissions,
        }
    }

    pub const fn served_from(mut self, url: &'static str) -> Self {
        self.document_url = Some(url);
        self
    }
    pub const fn owning_subtree(mut self) -> Self {
        self.owns_subtree = true;
        self
    }

    pub const fn pane(url: &'static str, component: crate::PageComponent) -> Self {
        Self {
            url,
            title: "",
            reports_title: true,
            favicon: true,
            component,
            dom_group: None,
            root_id: "main",
            root_class: "flex min-h-0 min-w-0 flex-1 flex-col",
            stylesheet: "./assets/index.css",
            html_attributes: r#"lang="en" class="h-full""#,
            body_class: "m-0 flex h-full min-h-0 flex-col overflow-hidden bg-background p-0 text-foreground antialiased",
            transparent: false,
            owns_subtree: false,
            permissions: &[],
            contract: None,
            document_url: None,
        }
    }

    pub const fn titled(mut self, title: &'static str) -> Self {
        self.title = title;
        self
    }

    pub const fn with_permissions(mut self, permissions: &'static [&'static str]) -> Self {
        self.permissions = permissions;
        self
    }

    pub const fn with_contract<S: vmux_api::UiStateSet, E: vmux_api::UiEventSet>(mut self) -> Self {
        self.permissions = vmux_api::UiContractPermissions::<S, E>::PERMISSIONS;
        #[cfg(feature = "host")]
        {
            self.contract = Some(|app| {
                app.add_plugins(vmux_ecs::UiPlugin::<S, E>::default());
            });
        }
        self
    }

    pub fn register_contract(&self, app: &mut bevy_app::App) {
        if let Some(install) = self.contract {
            install(app);
        }
    }

    pub const fn without_favicon(mut self) -> Self {
        self.favicon = false;
        self
    }
}

#[cfg(native_webview)]
pub(crate) struct PageShell<'a> {
    pub(crate) page: &'a Page,
    pub(crate) appearance: crate::webview::Appearance,
    pub(crate) initial_frame: Option<crate::webview::InitialFrame>,
}

#[cfg(native_webview)]
impl From<PageShell<'_>> for Response<Vec<u8>> {
    fn from(shell: PageShell<'_>) -> Self {
        let PageShell {
            page,
            appearance,
            initial_frame,
        } = shell;
        let scheme = match appearance {
            crate::webview::Appearance::Light => "light",
            crate::webview::Appearance::Dark | crate::webview::Appearance::System => "dark",
        };
        let favicon = if page.favicon {
            FaviconSource::vmux(page.url)
                .or_else(|| FaviconSource::vmux(page.document_url()))
                .map(|url| format!(r#"<link rel="icon" type="image/svg+xml" href="{url}"/>"#))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let surface = if page.transparent {
            String::new()
        } else {
            let (red, green, blue, _) = <(u8, u8, u8, u8)>::from(appearance);
            format!(
                "<style>html, body {{ color-scheme: {scheme}; background-color: var(--background, rgb({red}, {green}, {blue})); }}</style>"
            )
        };
        let head = format!(
            "<title>{}</title>\n<base href=\"/\"/>\n{surface}\n<link rel=\"stylesheet\" href=\"{}\"/>\n{favicon}",
            page.title, page.stylesheet,
        );
        let html_attributes = format!(
            r#"{} data-theme="{scheme}" style="color-scheme: {scheme}""#,
            page.html_attributes
        );
        let mut shell = crate::InterpreterShell::from((
            page.root_id,
            PlatformDocumentUrl::from(page.document_url()).0,
        ));
        shell.head = head;
        shell.html_attributes = html_attributes;
        shell.body_class = page.body_class.to_string();
        shell.root_class = page.root_class.to_string();
        shell.initial_frame = initial_frame.map(|f| f.script()).unwrap_or_default();
        shell.into()
    }
}

#[cfg(all(test, native_webview))]
mod shell_tests {
    use super::*;

    fn page() -> Page {
        Page::pane("file://", || unreachable!())
            .served_from("vmux://files/")
            .titled("Files")
    }

    #[test]
    fn the_interpreter_talks_to_the_origin_the_document_came_from() {
        let page = page();
        let html = String::from_utf8(
            Response::from(PageShell {
                page: &page,
                appearance: crate::Appearance::Dark,
                initial_frame: None,
            })
            .into_body(),
        )
        .unwrap();

        #[cfg(target_os = "windows")]
        let expected = r#"new NativeInterpreter("http://vmux.files", false)"#;
        #[cfg(not(target_os = "windows"))]
        let expected = r#"new NativeInterpreter("vmux://files", false)"#;
        assert!(html.contains(expected));
        assert!(
            !html.contains(r#"NativeInterpreter("file:"#),
            "no protocol handler answers `file://`, so nothing would reply to a fetch there"
        );
    }

    #[test]
    fn the_page_registers_its_vmux_favicon() {
        let page = Page::pane("vmux://history/", || unreachable!()).titled("History");
        let html = String::from_utf8(
            Response::from(PageShell {
                page: &page,
                appearance: crate::Appearance::Dark,
                initial_frame: None,
            })
            .into_body(),
        )
        .unwrap();

        assert!(html.contains("vmux://history/assets/favicons/history.svg"));
        assert!(html.contains("<title>History</title>"));
    }

    #[test]
    fn the_page_shell_paints_its_surface_before_the_component_mounts() {
        let page = Page::pane("vmux://start/", || unreachable!()).titled("Start");
        let html = String::from_utf8(
            Response::from(PageShell {
                page: &page,
                appearance: crate::Appearance::Dark,
                initial_frame: None,
            })
            .into_body(),
        )
        .unwrap();

        assert!(html.contains(
            "<body class=\"m-0 flex h-full min-h-0 flex-col overflow-hidden bg-background"
        ));
        assert!(html.contains(r#"data-theme="dark" style="color-scheme: dark""#));
        assert!(html.contains("background-color: var(--background, rgb(20, 20, 20))"));
    }

    #[test]
    fn the_page_shell_uses_the_resolved_light_surface_before_styles_load() {
        let page = Page::pane("vmux://start/", || unreachable!()).titled("Start");
        let html = String::from_utf8(
            Response::from(PageShell {
                page: &page,
                appearance: crate::Appearance::Light,
                initial_frame: None,
            })
            .into_body(),
        )
        .unwrap();

        assert!(html.contains(r#"data-theme="light" style="color-scheme: light""#));
        assert!(html.contains("background-color: var(--background, rgb(240, 240, 240))"));
    }

    #[test]
    fn the_page_shell_emits_csp_nonce_and_nosniff_headers() {
        let page = Page::pane("vmux://start/", || unreachable!()).titled("Start");
        let response = Response::from(PageShell {
            page: &page,
            appearance: crate::Appearance::Dark,
            initial_frame: None,
        });
        let csp = response
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .expect("CSP header");
        assert!(csp.contains("script-src 'self' 'nonce-"));
        assert!(csp.contains("frame-ancestors 'none'"));
        assert_eq!(
            response
                .headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let html = String::from_utf8(response.into_body()).unwrap();
        assert!(html.contains("<script nonce=\""));
        assert!(html.contains("<script type=\"module\" nonce=\""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first() -> dioxus_core::Element {
        dioxus_core::VNode::empty()
    }

    fn second() -> dioxus_core::Element {
        dioxus_core::VNode::empty()
    }

    #[test]
    fn a_subtree_page_answers_below_its_url_without_reaching_a_sibling() {
        let list = Page::pane("vmux://agents/", first).titled("Agents");
        let chat = Page::pane("vmux://sessions/", first)
            .titled("Sessions")
            .owning_subtree();

        assert!(chat.answers_for("vmux://sessions/"));
        assert!(chat.answers_for("vmux://sessions/claude/sess-7"));
        assert!(!chat.answers_for("vmux://agents/"));
        assert!(list.answers_for("vmux://agents/"));
        assert!(!list.answers_for("vmux://agents/anything"));
    }

    #[test]
    fn a_logical_route_change_preserves_the_matching_document_dom() {
        let mut directory = Page::pane("vmux://knowledge/", first).served_from("vmux://files/");
        directory.dom_group = Some("editor");
        let mut file = Page::pane("file://", second).served_from("vmux://files/");
        file.dom_group = Some("editor");

        assert!(directory.preserves_dom_for(&file));
    }

    #[test]
    fn a_route_owned_by_the_same_page_preserves_its_dom() {
        let page = Page::pane("vmux://sessions/", first).owning_subtree();

        assert!(page.preserves_dom_for(&page));
    }

    #[test]
    fn an_unshared_group_or_document_change_replaces_the_dom() {
        let mut current = Page::pane("vmux://knowledge/", first);
        current.dom_group = Some("editor");
        let unshared = Page::pane("file://", first);
        let mut other_group = Page::pane("file://", first);
        other_group.dom_group = Some("other");
        let mut document_changed = Page::pane("file://", first).served_from("vmux://files/");
        document_changed.dom_group = Some("editor");

        assert!(!current.preserves_dom_for(&unshared));
        assert!(!current.preserves_dom_for(&other_group));
        assert!(!current.preserves_dom_for(&document_changed));
    }
}
