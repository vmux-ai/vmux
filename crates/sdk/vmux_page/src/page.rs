use std::marker::PhantomData;
use std::ptr;

use bevy_ecs::prelude::Component;
#[cfg(native_webview)]
use vmux_ui::favicon::FaviconUrl;
#[cfg(native_webview)]
use wry::http::Response;

#[cfg(native_webview)]
use crate::platform::PlatformDocumentUrl;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    Light,
    #[default]
    Dark,
    System,
}

impl From<Appearance> for (u8, u8, u8, u8) {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => (240, 240, 240, 255),
            Appearance::Dark | Appearance::System => (20, 20, 20, 255),
        }
    }
}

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
    pub const DEFAULT: Self = Self {
        url: "",
        document_url: None,
        title: "",
        reports_title: true,
        favicon: true,
        component: dioxus_core::VNode::empty,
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
    };
}

#[derive(Clone, Copy, Debug)]
pub struct ContractBinding<S, E>(PhantomData<fn() -> (S, E)>);

impl<S: vmux_api::UiStateSet, E: vmux_api::UiEventSet> ContractBinding<S, E> {
    pub const PERMISSIONS: &'static [&'static str] =
        vmux_api::UiContractPermissions::<S, E>::PERMISSIONS;
    #[cfg(feature = "host")]
    pub const INSTALL: Option<fn(&mut bevy_app::App)> = Some(|app| {
        app.add_plugins(vmux_ecs::UiPlugin::<S, E>::default());
    });
    #[cfg(not(feature = "host"))]
    pub const INSTALL: Option<fn(&mut bevy_app::App)> = None;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomPreserved(pub bool);

impl From<(&Page, &Page)> for DomPreserved {
    fn from((current, next): (&Page, &Page)) -> Self {
        Self(
            ptr::eq(current, next)
                || (current.document_url.unwrap_or(current.url)
                    == next.document_url.unwrap_or(next.url)
                    && current.dom_group.is_some()
                    && current.dom_group == next.dom_group),
        )
    }
}

impl From<&Page> for vmux_api::UiEventPermissions {
    fn from(page: &Page) -> Self {
        Self {
            url: page.url,
            owns_subtree: page.owns_subtree,
            permissions: page.permissions,
        }
    }
}

#[cfg(native_webview)]
pub(crate) struct PageShell<'a> {
    pub(crate) page: &'a Page,
    pub(crate) appearance: Appearance,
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
            Appearance::Light => "light",
            Appearance::Dark | Appearance::System => "dark",
        };
        let document_url = page.document_url.unwrap_or(page.url);
        let favicon = if page.favicon {
            String::try_from(FaviconUrl(page.url))
                .ok()
                .or_else(|| String::try_from(FaviconUrl(document_url)).ok())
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
            PlatformDocumentUrl::from(document_url).0,
        ));
        shell.head = head;
        shell.html_attributes = html_attributes;
        shell.body_class = page.body_class.to_string();
        shell.root_class = page.root_class.to_string();
        shell.initial_frame = initial_frame.as_ref().map(String::from).unwrap_or_default();
        shell.into()
    }
}

#[cfg(all(test, native_webview))]
mod shell_tests {
    use super::*;

    fn page() -> Page {
        Page {
            url: "file://",
            document_url: Some("vmux://files/"),
            title: "Files",
            component: || unreachable!(),
            ..Page::DEFAULT
        }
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
        let page = Page {
            url: "vmux://history/",
            title: "History",
            component: || unreachable!(),
            ..Page::DEFAULT
        };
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
        let page = Page {
            url: "vmux://start/",
            title: "Start",
            component: || unreachable!(),
            ..Page::DEFAULT
        };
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
        let page = Page {
            url: "vmux://start/",
            title: "Start",
            component: || unreachable!(),
            ..Page::DEFAULT
        };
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
        let page = Page {
            url: "vmux://start/",
            title: "Start",
            component: || unreachable!(),
            ..Page::DEFAULT
        };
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
    fn a_logical_route_change_preserves_the_matching_document_dom() {
        let directory = Page {
            url: "vmux://knowledge/",
            document_url: Some("vmux://files/"),
            component: first,
            dom_group: Some("editor"),
            ..Page::DEFAULT
        };
        let file = Page {
            url: "file://",
            document_url: Some("vmux://files/"),
            component: second,
            dom_group: Some("editor"),
            ..Page::DEFAULT
        };

        assert!(DomPreserved::from((&directory, &file)).0);
    }

    #[test]
    fn a_route_owned_by_the_same_page_preserves_its_dom() {
        let page = Page {
            url: "vmux://sessions/",
            component: first,
            owns_subtree: true,
            ..Page::DEFAULT
        };

        assert!(DomPreserved::from((&page, &page)).0);
    }

    #[test]
    fn an_unshared_group_or_document_change_replaces_the_dom() {
        let current = Page {
            url: "vmux://knowledge/",
            component: first,
            dom_group: Some("editor"),
            ..Page::DEFAULT
        };
        let unshared = Page {
            url: "file://",
            component: first,
            ..Page::DEFAULT
        };
        let other_group = Page {
            url: "file://",
            component: first,
            dom_group: Some("other"),
            ..Page::DEFAULT
        };
        let document_changed = Page {
            url: "file://",
            document_url: Some("vmux://files/"),
            component: first,
            dom_group: Some("editor"),
            ..Page::DEFAULT
        };

        assert!(!DomPreserved::from((&current, &unshared)).0);
        assert!(!DomPreserved::from((&current, &other_group)).0);
        assert!(!DomPreserved::from((&current, &document_changed)).0);
    }
}
