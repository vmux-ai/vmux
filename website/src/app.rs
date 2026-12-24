use dioxus::prelude::*;
use dioxus_primitives::toast::ToastProvider;

use crate::i18n::Locale;
use crate::lightbox::{LightboxModal, provide_lightbox};
use crate::site::{DeepLinkPromptToast, provide_deep_link_prompt};
use crate::{features, framework, landing, legal, products, ui_catalog, use_cases};

const PRODUCT_TITLE: &str = "Vmux — Browser + Agent + Tools";
const PRODUCT_DESCRIPTION: &str = "Vmux is Browser + Agent + Tools in one open-source Rust workspace: a Chromium browser, any ACP agent, and real tools built around your work—starting with programming and expanding to everyday and creative tasks.";
const PRODUCTS_TITLE: &str = "Vmux Products — Desktop, TUI, Mobile, CLI & Service";
const PRODUCTS_DESCRIPTION: &str = "One portable Rust ECS host powering Vmux Desktop, Vmux TUI, Vmux Mobile, and the headless Vmux CLI & Service.";
const USE_CASES_TITLE: &str = "Vmux Use Cases — Real work, end to end";
const USE_CASES_DESCRIPTION: &str = "See how Vmux combines live Chromium pages, any ACP agent, and native workspace tools for software engineering, travel planning, shopping research, and cooking.";
const FEATURES_TITLE: &str = "Vmux Features — What Vmux provides";
const FEATURES_DESCRIPTION: &str = "Window-Space-Tab-Pane-Stack layout, Chromium browser, local Knowledge notes, any ACP agent, native Code & Git, built-in Linux VM, iOS Simulator, and encrypted Remote Access.";
const FRAMEWORK_TITLE: &str = "Vmux Framework — Cross-platform Rust, made easy";
const FRAMEWORK_DESCRIPTION: &str = "Build Desktop, Web, TUI, Mobile, and Service apps on one progressive Bevy ECS + Dioxus architecture with vmux-ship and MIT / Apache-2.0 SDK crates.";
const UI_TITLE: &str = "Vmux UI — Dioxus Component Library & Design System";
const UI_DESCRIPTION: &str = "Explore vmux_ui setup, Tailwind CSS v4 semantic tokens, 6 live theme presets, interactive Dioxus components, and 56+ built-in icons.";
const OG_IMAGE: &str = "https://vmux.ai/og-v2.jpg";

#[component]
pub fn App() -> Element {
    let _ = use_context_provider(|| {
        vmux_ui::transport::HostBinding(std::rc::Rc::new(crate::web_host::WebPageHost))
    });
    let _ = crate::i18n::provide_locale();
    let _ = crate::hooks::provide_active_popup();
    let _ = provide_lightbox();
    let _ = provide_deep_link_prompt();
    rsx! {
        document::Meta { charset: "UTF-8" }
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1" }
        document::Link { rel: "icon", r#type: "image/svg+xml", href: "/favicon.svg" }
        document::Link { rel: "icon", href: "/favicon.ico", sizes: "any" }
        document::Link { rel: "icon", r#type: "image/png", sizes: "64x64", href: "/favicon.png" }
        document::Link { rel: "apple-touch-icon", sizes: "180x180", href: "/apple-touch-icon.png" }
        document::Stylesheet { href: "/style.css" }
        ToastProvider {
            Router::<Route> {}
            LightboxModal {}
            DeepLinkPromptToast {}
        }
    }
}

#[derive(Routable, Clone, PartialEq)]
#[rustfmt::skip]
pub enum Route {
    #[route("/")]
    Home {},
    #[route("/_home")]
    HomeStatic {},
    #[route("/use-cases")]
    UseCasesPage {},
    #[route("/products")]
    ProductsPage {},
    #[route("/features")]
    FeaturesPage {},
    #[route("/dx")]
    DxPage {},
    #[route("/sdk")]
    SdkPage {},
    #[route("/framework")]
    FrameworkPage {},
    #[route("/ui")]
    UiPage {},
    #[route("/ui/desktop")]
    UiDesktopPage {},
    #[route("/privacy")]
    PrivacyPage {},
    #[route("/support")]
    SupportPage {},
    #[route("/:lang")]
    LocaleHome { lang: String },
    #[route("/:lang/use-cases")]
    LocaleUseCasesPage { lang: String },
    #[route("/:lang/products")]
    LocaleProductsPage { lang: String },
    #[route("/:lang/features")]
    LocaleFeaturesPage { lang: String },
    #[route("/:lang/dx")]
    LocaleDxPage { lang: String },
    #[route("/:lang/sdk")]
    LocaleSdkPage { lang: String },
    #[route("/:lang/framework")]
    LocaleFrameworkPage { lang: String },
    #[route("/:lang/ui")]
    LocaleUiPage { lang: String },
    #[route("/:lang/ui/desktop")]
    LocaleUiDesktopPage { lang: String },
    #[route("/:lang/privacy")]
    LocalePrivacyPage { lang: String },
    #[route("/:lang/support")]
    LocaleSupportPage { lang: String },
}

impl Route {
    pub fn home(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleHome {
                lang: prefix.to_string(),
            },
            None => Self::Home {},
        }
    }

    pub fn use_cases(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleUseCasesPage {
                lang: prefix.to_string(),
            },
            None => Self::UseCasesPage {},
        }
    }

    pub fn products(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleProductsPage {
                lang: prefix.to_string(),
            },
            None => Self::ProductsPage {},
        }
    }

    pub fn features(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleFeaturesPage {
                lang: prefix.to_string(),
            },
            None => Self::FeaturesPage {},
        }
    }

    pub fn framework(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleSdkPage {
                lang: prefix.to_string(),
            },
            None => Self::SdkPage {},
        }
    }

    pub fn ui(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleUiPage {
                lang: prefix.to_string(),
            },
            None => Self::UiPage {},
        }
    }

    pub fn ui_desktop(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleUiDesktopPage {
                lang: prefix.to_string(),
            },
            None => Self::UiDesktopPage {},
        }
    }

    pub fn privacy(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocalePrivacyPage {
                lang: prefix.to_string(),
            },
            None => Self::PrivacyPage {},
        }
    }

    pub fn support(locale: Locale) -> Self {
        match locale.url_prefix() {
            Some(prefix) => Self::LocaleSupportPage {
                lang: prefix.to_string(),
            },
            None => Self::SupportPage {},
        }
    }

    pub fn base_path(&self) -> &'static str {
        match self {
            Self::Home {} | Self::HomeStatic {} | Self::LocaleHome { .. } => "/",
            Self::UseCasesPage {} | Self::LocaleUseCasesPage { .. } => "/use-cases",
            Self::ProductsPage {} | Self::LocaleProductsPage { .. } => "/products",
            Self::FeaturesPage {} | Self::LocaleFeaturesPage { .. } => "/features",
            Self::DxPage {}
            | Self::SdkPage {}
            | Self::FrameworkPage {}
            | Self::LocaleDxPage { .. }
            | Self::LocaleSdkPage { .. }
            | Self::LocaleFrameworkPage { .. } => "/sdk",
            Self::UiPage {} | Self::LocaleUiPage { .. } => "/ui",
            Self::UiDesktopPage {} | Self::LocaleUiDesktopPage { .. } => "/ui/desktop",
            Self::PrivacyPage {} | Self::LocalePrivacyPage { .. } => "/privacy",
            Self::SupportPage {} | Self::LocaleSupportPage { .. } => "/support",
        }
    }

    pub fn for_locale(&self, target: Locale) -> Self {
        match self.base_path() {
            "/use-cases" => Self::use_cases(target),
            "/products" => Self::products(target),
            "/features" => Self::features(target),
            "/sdk" | "/framework" => Self::framework(target),
            "/ui" => Self::ui(target),
            "/ui/desktop" => Self::ui_desktop(target),
            "/privacy" => Self::privacy(target),
            "/support" => Self::support(target),
            _ => Self::home(target),
        }
    }

    pub fn is_use_cases(&self) -> bool {
        matches!(
            self,
            Self::UseCasesPage {} | Self::LocaleUseCasesPage { .. }
        )
    }

    pub fn is_products(&self) -> bool {
        matches!(
            self,
            Self::ProductsPage {} | Self::LocaleProductsPage { .. }
        )
    }

    pub fn is_features(&self) -> bool {
        matches!(
            self,
            Self::FeaturesPage {} | Self::LocaleFeaturesPage { .. }
        )
    }

    pub fn is_framework(&self) -> bool {
        matches!(
            self,
            Self::SdkPage {}
                | Self::FrameworkPage {}
                | Self::DxPage {}
                | Self::LocaleSdkPage { .. }
                | Self::LocaleFrameworkPage { .. }
                | Self::LocaleDxPage { .. }
        )
    }

    pub fn is_ui(&self) -> bool {
        matches!(
            self,
            Self::UiPage {}
                | Self::LocaleUiPage { .. }
                | Self::UiDesktopPage {}
                | Self::LocaleUiDesktopPage { .. }
        )
    }
}

pub fn all_static_paths() -> Vec<String> {
    let mut routes = vec![
        "/".to_string(),
        "/_home".to_string(),
        "/use-cases".to_string(),
        "/products".to_string(),
        "/features".to_string(),
        "/dx".to_string(),
        "/sdk".to_string(),
        "/framework".to_string(),
        "/ui".to_string(),
        "/ui/desktop".to_string(),
        "/privacy".to_string(),
        "/support".to_string(),
    ];
    for &locale in Locale::ALL {
        if let Some(prefix) = locale.url_prefix() {
            routes.push(format!("/{prefix}"));
            routes.push(format!("/{prefix}/use-cases"));
            routes.push(format!("/{prefix}/products"));
            routes.push(format!("/{prefix}/features"));
            routes.push(format!("/{prefix}/sdk"));
            routes.push(format!("/{prefix}/framework"));
            routes.push(format!("/{prefix}/ui"));
            routes.push(format!("/{prefix}/ui/desktop"));
            routes.push(format!("/{prefix}/privacy"));
            routes.push(format!("/{prefix}/support"));
        }
    }
    routes
}

#[server(endpoint = "static_routes", output = server_fn::codec::Json)]
async fn static_routes() -> Result<Vec<String>, ServerFnError> {
    Ok(all_static_paths())
}

#[component]
fn Metadata(
    title: String,
    description: String,
    keywords: String,
    base_path: &'static str,
    locale: Locale,
) -> Element {
    let url = locale.canonical_url(base_path);
    let default_url = Locale::EnUs.canonical_url(base_path);
    rsx! {
        document::Title { "{title}" }
        document::Link { rel: "canonical", href: "{url}" }
        document::Link { rel: "alternate", hreflang: "x-default", href: "{default_url}" }
        for alt_locale in Locale::ALL {
            document::Link {
                rel: "alternate",
                hreflang: "{alt_locale.code()}",
                href: "{alt_locale.canonical_url(base_path)}",
            }
        }
        document::Meta { name: "description", content: "{description}" }
        document::Meta { name: "keywords", content: "{keywords}" }
        document::Meta { property: "og:type", content: "website" }
        document::Meta { property: "og:site_name", content: "Vmux" }
        document::Meta { property: "og:url", content: "{url}" }
        document::Meta { property: "og:title", content: "{title}" }
        document::Meta { property: "og:description", content: "{description}" }
        document::Meta { property: "og:image", content: OG_IMAGE }
        document::Meta { property: "og:image:type", content: "image/jpeg" }
        document::Meta { property: "og:image:width", content: "1200" }
        document::Meta { property: "og:image:height", content: "630" }
        document::Meta { property: "og:image:alt", content: "{title}" }
        document::Meta { name: "twitter:card", content: "summary_large_image" }
        document::Meta { name: "twitter:title", content: "{title}" }
        document::Meta { name: "twitter:description", content: "{description}" }
        document::Meta { name: "twitter:image", content: OG_IMAGE }
        document::Meta { name: "twitter:image:alt", content: "{title}" }
    }
}

fn resolve_locale(lang: Option<&str>) -> Locale {
    let resolved = lang
        .and_then(Locale::from_url_prefix)
        .unwrap_or(Locale::EnUs);
    crate::i18n::sync_route_locale(resolved);
    resolved
}

#[component]
fn HomeView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        PRODUCT_TITLE.to_string()
    } else {
        format!("Vmux — {}", locale.lookup("hero-title"))
    };
    let description = if locale == Locale::EnUs {
        PRODUCT_DESCRIPTION.to_string()
    } else {
        locale.lookup("hero-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux, browser, agent, tools, chromium, ACP agents, editor, terminal, rust, open source".to_string(),
            base_path: "/",
            locale,
        }
        landing::Landing {}
    }
}

#[component]
fn Home() -> Element {
    let locale = resolve_locale(None);
    rsx! { HomeView { locale } }
}

#[component]
fn HomeStatic() -> Element {
    let locale = resolve_locale(None);
    rsx! { HomeView { locale } }
}

#[component]
fn LocaleHome(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { HomeView { locale } }
}

#[component]
fn UseCasesView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        USE_CASES_TITLE.to_string()
    } else {
        format!("Vmux — {}", locale.lookup("uc-title"))
    };
    let description = if locale == Locale::EnUs {
        USE_CASES_DESCRIPTION.to_string()
    } else {
        locale.lookup("uc-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux use cases, browser, ACP agents, code editor, terminal, workflows".to_string(),
            base_path: "/use-cases",
            locale,
        }
        use_cases::UseCases {}
    }
}

#[component]
fn UseCasesPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { UseCasesView { locale } }
}

#[component]
fn LocaleUseCasesPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { UseCasesView { locale } }
}

#[component]
fn ProductsView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        PRODUCTS_TITLE.to_string()
    } else {
        format!("Vmux — {}", locale.lookup("prod-title"))
    };
    let description = if locale == Locale::EnUs {
        PRODUCTS_DESCRIPTION.to_string()
    } else {
        locale.lookup("prod-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux desktop, vmux tui, vmux mobile, ios companion, vmux cli, rust ecs service".to_string(),
            base_path: "/products",
            locale,
        }
        products::Products {}
    }
}

#[component]
fn ProductsPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { ProductsView { locale } }
}

#[component]
fn LocaleProductsPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { ProductsView { locale } }
}

#[component]
fn FeaturesView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        FEATURES_TITLE.to_string()
    } else {
        format!("Vmux — {}", locale.lookup("features-title"))
    };
    let description = if locale == Locale::EnUs {
        FEATURES_DESCRIPTION.to_string()
    } else {
        locale.lookup("features-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux features, tmux layout, spaces, browser, knowledge notes, ACP agents, code editor, linux vm".to_string(),
            base_path: "/features",
            locale,
        }
        features::Features {}
    }
}

#[component]
fn FeaturesPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { FeaturesView { locale } }
}

#[component]
fn LocaleFeaturesPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { FeaturesView { locale } }
}

#[component]
fn FrameworkView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        FRAMEWORK_TITLE.to_string()
    } else {
        format!("Vmux Framework — {}", locale.lookup("fw-title"))
    };
    let description = if locale == Locale::EnUs {
        FRAMEWORK_DESCRIPTION.to_string()
    } else {
        locale.lookup("fw-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux framework, rust gui, bevy ecs, dioxus, cross-platform, MIT, Apache-2.0".to_string(),
            base_path: "/sdk",
            locale,
        }
        framework::Framework {}
    }
}

#[component]
fn SdkPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { FrameworkView { locale } }
}

#[component]
fn LocaleSdkPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { FrameworkView { locale } }
}

#[component]
fn FrameworkPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { FrameworkView { locale } }
}

#[component]
fn LocaleFrameworkPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { FrameworkView { locale } }
}

#[component]
fn DxPage() -> Element {
    rsx! { FrameworkPage {} }
}

#[component]
fn LocaleDxPage(lang: String) -> Element {
    rsx! { LocaleFrameworkPage { lang } }
}

#[component]
fn UiView(locale: Locale) -> Element {
    let title = if locale == Locale::EnUs {
        UI_TITLE.to_string()
    } else {
        format!("Vmux UI — {}", locale.lookup("ui-title"))
    };
    let description = if locale == Locale::EnUs {
        UI_DESCRIPTION.to_string()
    } else {
        locale.lookup("ui-subtitle").to_string()
    };
    rsx! {
        Metadata {
            title,
            description,
            keywords: "vmux_ui, dioxus components, tailwind v4, design system, oklch themes, rust ui library".to_string(),
            base_path: "/ui",
            locale,
        }
        ui_catalog::UiCatalog {}
    }
}

#[component]
fn UiPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { UiView { locale } }
}

#[component]
fn LocaleUiPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { UiView { locale } }
}

#[component]
fn UiDesktopView(locale: Locale) -> Element {
    rsx! {
        Metadata {
            title: "Vmux Desktop Components — Product UI Gallery & Visual QA".to_string(),
            description: "Shared Vmux Desktop chrome and product surfaces—Side Sheet, Window Header, Start Page, and 2-pane Session + Git Review—in Light and Dark.".to_string(),
            keywords: "vmux desktop ui, side sheet, design system qa, dioxus, oklch".to_string(),
            base_path: "/ui/desktop",
            locale,
        }
        ui_catalog::UiDesktopGallery {}
    }
}

#[component]
fn UiDesktopPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { UiDesktopView { locale } }
}

#[component]
fn LocaleUiDesktopPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { UiDesktopView { locale } }
}

#[component]
fn PrivacyView(locale: Locale) -> Element {
    rsx! {
        Metadata {
            title: "Privacy Policy — Vmux".to_string(),
            description: "How Vmux Desktop, the Vmux iOS companion app, and the encrypted QUIC relay handle your data.".to_string(),
            keywords: "Vmux privacy policy, QUIC relay, end-to-end encryption, local-first".to_string(),
            base_path: "/privacy",
            locale,
        }
        legal::Privacy {}
    }
}

#[component]
fn PrivacyPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { PrivacyView { locale } }
}

#[component]
fn LocalePrivacyPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { PrivacyView { locale } }
}

#[component]
fn SupportView(locale: Locale) -> Element {
    rsx! {
        Metadata {
            title: "Support — Vmux".to_string(),
            description: "Help, guides, issue tracking, and security contact channels for Vmux Desktop and iOS.".to_string(),
            keywords: "Vmux support, help, iOS companion, GitHub issues".to_string(),
            base_path: "/support",
            locale,
        }
        legal::Support {}
    }
}

#[component]
fn SupportPage() -> Element {
    let locale = resolve_locale(None);
    rsx! { SupportView { locale } }
}

#[component]
fn LocaleSupportPage(lang: String) -> Element {
    let locale = resolve_locale(Some(&lang));
    rsx! { SupportView { locale } }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use dioxus::history::{History, MemoryHistory, provide_history_context};

    use super::*;

    #[derive(Clone, PartialEq, Props)]
    struct HarnessProps {
        path: &'static str,
    }

    #[component]
    fn Harness(props: HarnessProps) -> Element {
        provide_history_context(
            Rc::new(MemoryHistory::with_initial_path(props.path)) as Rc<dyn History>
        );
        let _ = crate::i18n::provide_locale();
        let _ = provide_lightbox();
        let _ = provide_deep_link_prompt();
        rsx! {
            ToastProvider {
                Router::<Route> {}
                LightboxModal {}
                DeepLinkPromptToast {}
            }
        }
    }

    fn render_route(path: &'static str) -> String {
        let mut dom = VirtualDom::new_with_props(Harness, HarnessProps { path });
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn routes_render_streamlined_nav_visuals_and_zero_internal_doc_links() {
        for path in ["/", "/use-cases", "/features", "/sdk", "/ui", "/support"] {
            let html = render_route(path);
            assert!(html.contains("Use cases"), "{path} missing Use cases nav");
            assert!(html.contains("Features"), "{path} missing Features nav");
            assert!(html.contains(">SDK<"), "{path} missing SDK nav");
            assert!(html.contains(">UI<"), "{path} missing UI nav");
            assert!(html.contains("GitHub"), "{path} missing GitHub nav");
            assert!(
                html.contains("data-mobile-nav-toggle"),
                "{path} missing mobile top-nav menu toggle"
            );
            assert!(
                !html.contains("href=\"/docs"),
                "{path} still links to internal /docs"
            );
        }

        let landing_html = render_route("/");
        assert!(landing_html.contains("cursor-zoom-in"));

        let use_cases_html = render_route("/use-cases");
        assert!(use_cases_html.contains("cursor-zoom-in"));
        assert!(use_cases_html.contains("Chapter timeline"));
        assert!(use_cases_html.contains("Filter workflows or tags..."));
        assert!(use_cases_html.contains("Start Session"));
        assert!(use_cases_html.contains("id=\"ios-simulator\""));
        assert!(use_cases_html.contains("id=\"multi-agent-review\""));
        assert!(use_cases_html.contains("id=\"incident-triage\""));
        assert!(use_cases_html.contains("/screenshots/feature-simulator.png"));

        let en = crate::i18n::Locale::EnUs;
        let ja = crate::i18n::Locale::Ja;
        for key in [
            "ui-copy",
            "uc-title",
            "feat-layout-lead",
            "demo-make-a-pr-title",
            "fw-qs-title",
            "pillar-01-title",
        ] {
            let localized = ja.lookup(key);
            assert!(!localized.is_empty(), "missing Japanese key {key}");
            assert_ne!(
                localized,
                en.lookup(key),
                "Japanese key {key} fell back to English"
            );
        }
        assert_eq!(
            ja.lookup("hero-title"),
            "ブラウザ + エージェント + ツール。"
        );
        assert_eq!(ja.lookup("nav-framework"), "SDK");

        let features_html = render_route("/features");
        assert!(features_html.contains("cursor-zoom-in"));
        assert!(features_html.contains("data-feature=\"layout\""));
        assert!(features_html.contains("features-layout-video"));

        let framework_html = render_route("/framework");
        assert!(framework_html.contains("cursor-zoom-in"));
        assert!(!framework_html.contains("Electron"));
        assert!(framework_html.contains("id=\"about\""));
        assert!(framework_html.contains("id=\"quickstart\""));
        assert!(framework_html.contains("id=\"architecture\""));
        assert!(
            framework_html.find("id=\"about\"").unwrap()
                < framework_html.find("id=\"quickstart\"").unwrap()
        );
        assert!(
            framework_html.find("id=\"quickstart\"").unwrap()
                < framework_html.find("id=\"architecture\"").unwrap()
        );
        assert!(framework_html.contains("id=\"ecs-architecture\""));
        assert!(framework_html.contains("id=\"host\""));
        assert!(framework_html.contains("id=\"plugins\""));
        assert!(framework_html.contains("id=\"state-and-events\""));
        assert!(framework_html.contains("id=\"extend-vmux\""));
        assert!(framework_html.contains("id=\"examples\""));
        assert!(framework_html.contains("id=\"testing\""));
        assert!(framework_html.contains("id=\"crates\""));
        assert!(framework_html.contains("id=\"licensing\""));
        assert!(framework_html.contains("vmux example mobile"));
        assert!(framework_html.contains("vmux_tui_dom"));
        assert!(
            framework_html.find("id=\"ecs-architecture\"").unwrap()
                < framework_html.find("id=\"state-and-events\"").unwrap()
        );
        assert!(
            framework_html.find("id=\"state-and-events\"").unwrap()
                < framework_html.find("id=\"plugins\"").unwrap()
        );
        assert!(
            framework_html.find("id=\"plugins\"").unwrap()
                < framework_html.find("id=\"host\"").unwrap()
        );
        assert!(framework_html.contains("Host ECS"));
        assert!(framework_html.contains("Declarative UI"));
        assert!(!framework_html.contains("External Drivers"));
        assert!(framework_html.contains("Platform / Async Channels"));
        assert!(framework_html.contains("data-arch-depth-switcher"));
        assert!(framework_html.contains("id=\"ship-workflow\""));
        assert!(framework_html.contains("data-ship-workflow-diagram"));
        assert!(framework_html.contains("Host ↔ UI"));
        assert!(framework_html.contains("tests/headless_todo.rs"));
        assert!(framework_html.contains("/screenshots/feature-inspector.png"));
        assert!(framework_html.contains("vmux new todo_app"));
        assert!(framework_html.contains("TodoPlugin"));
        assert!(framework_html.contains("IoTask"));
        assert!(!framework_html.contains("TodoSyncDriver"));
        assert!(!framework_html.contains("(2 Tracks)"));
        assert!(!framework_html.contains("in 2 commands"));
        assert!(framework_html.contains("Dioxus Rust UI"));
        assert!(framework_html.contains("React / JS UI"));
        assert!(framework_html.contains("TodoUiState"));
        assert!(framework_html.contains("AddTodo"));
        assert!(framework_html.contains("vmux release"));
        assert!(framework_html.contains("vmux dx release"));
        assert!(!framework_html.contains("player-shell-framework"));
        assert!(!framework_html.contains("dx build --platform web --release"));
        assert!(!framework_html.contains("cargo run --release --bin service"));
        assert!(framework_html.contains("/screenshots/feature-ui-gallery.png"));
        assert!(framework_html.contains("DesktopPlugin"));
        assert!(framework_html.contains("WebPlugin"));
        assert!(framework_html.contains("TuiHostPlugin"));
        assert!(framework_html.contains("TodoPlugin"));
        assert!(framework_html.contains("src/todo.rs"));
        assert!(framework_html.contains("SystemParam"));
        for banned in [
            "/screenshots/browser-shared.png",
            "/screenshots/layout-panes.png",
            "/screenshots/feature-simulator.png",
            "/screenshots/containers-vm.png",
            "/screenshots/usecase-",
        ] {
            assert!(
                !framework_html.contains(banned),
                "/framework must stay code/IDE-oriented and not embed consumer screenshot '{banned}'"
            );
        }
        let licensing_start = framework_html
            .find("id=\"licensing\"")
            .expect("/framework missing licensing section");
        let licensing_html = &framework_html[licensing_start..];
        assert!(
            !licensing_html.contains("text-link\">MIT OR Apache-2.0"),
            "non-link license heading must not use link color"
        );
        assert!(
            !licensing_html.contains("Inspect crates/sdk/vmux_sdk/Cargo.toml"),
            "licensing footer links must not render a hover-only Try in Vmux button"
        );
        let state_start = framework_html
            .find("id=\"state-and-events\"")
            .expect("/framework missing state-and-events section");
        let plugins_start = framework_html[state_start..]
            .find("id=\"plugins\"")
            .map(|rel| state_start + rel)
            .expect("/framework missing plugins section");
        let state_html = &framework_html[state_start..plugins_start];
        assert!(
            !state_html.contains("/screenshots/feature-inspector.png"),
            "state-and-events must not embed unrelated ECS Inspector figure"
        );
        assert!(
            !framework_html.contains("shell-prompt\">$ </span>Created Vmux"),
            "terminal output lines must not get a fake $ prompt"
        );
        assert!(
            !framework_html.contains("01</span>") || !framework_html.contains(">1. Create an app"),
            "workflow steps must not double-number (01 1.)"
        );
        assert!(
            features_html.contains("role=\"tablist\"") && features_html.contains(">TUI<"),
            "/features must render opt-in client switcher on multi-client features"
        );
        assert!(
            features_html.contains("/screenshots/feature-tools-acp.png")
                && features_html.contains("/screenshots/feature-knowledge.png")
                && features_html.contains("/screenshots/feature-http.png")
                && !features_html.contains("data-interactive-demo="),
            "/features must render real app screenshots/videos and zero custom mock components"
        );
        assert!(
            use_cases_html.contains("role=\"tablist\"") && use_cases_html.contains(">CLI<"),
            "/use-cases must render opt-in client switcher on multi-client demos"
        );
        assert!(
            framework_html.contains("role=\"tablist\"")
                && framework_html.contains(">Service<")
                && framework_html.contains(">JS/TS<")
                && framework_html.contains("@vmux/sdk")
                && framework_html.contains("WebPlugin")
                && framework_html.contains("QueryPlugin")
                && framework_html.contains("vmux release --platform tui"),
            "/framework must render 2-track Full Rust / JS SDK switchers, vmux_query, and JS/TS target"
        );
        assert!(
            framework_html.contains("data-framework=\"design-system\"")
                && framework_html.contains("/ui#quickstart"),
            "/sdk must render concise UI & Theming section linking to /ui#quickstart"
        );
        let examples_start = framework_html
            .find("id=\"examples\"")
            .expect("/framework missing examples section");
        let extend_start = framework_html[examples_start..]
            .find("id=\"extend-vmux\"")
            .map(|rel| examples_start + rel)
            .expect("/framework missing extend-vmux section");
        let examples_html = &framework_html[examples_start..extend_start];
        assert!(
            !examples_html.contains("tracking-[0.06em] text-text-muted\">Desktop"),
            "ExampleCard must not render redundant client target pill next to example name"
        );
    }

    #[test]
    fn localized_routes_render_in_target_language_with_prefixed_links_and_static_paths() {
        let ja_home = render_route("/ja");
        assert!(
            !ja_home.contains("href=\"/features#"),
            "/ja landing must localize pillar links instead of emitting unprefixed /features#"
        );
        assert!(ja_home.contains("href=\"/ja/features#browser\""));

        let en_features = render_route("/features");
        assert!(
            en_features.contains("Chapter timeline") || en_features.contains("role=\"group\""),
            "/features must render chapter timeline on #layout"
        );

        let ja_features = render_route("/ja/features");
        assert!(
            ja_features.contains("data-vmux-annotations-preview")
                && !ja_features.contains(">Pick page<")
                && !ja_features.contains(">Send 2 to Session<"),
            "/ja/features must render localized Japanese labels in shared AnnotationTray"
        );
        let ar_features = render_route("/ar/features");
        assert!(
            ar_features.contains("data-vmux-annotations-preview")
                && !ar_features.contains(">Pick page<"),
            "/ar/features must render localized Arabic labels in shared AnnotationTray"
        );

        let ja_framework = render_route("/ja/framework");
        assert!(ja_framework.contains("Rust 1つで、あらゆる環境へ。"));
        assert!(ja_framework.contains("href=\"/ja/features\""));
        assert!(ja_framework.contains("href=\"/ja/use-cases\""));
        assert!(ja_framework.contains("href=\"/ja/framework#quickstart\""));

        let ko_use_cases = render_route("/ko/use-cases");
        assert!(ko_use_cases.contains("href=\"/ko/features\""));

        let ja_products = render_route("/ja/products");
        assert!(ja_products.contains("Desktop"));
        assert!(ja_products.contains("TUI"));
        assert!(ja_products.contains("Mobile"));
        assert!(ja_products.contains("CLI"));

        let ja_ui = render_route("/ja/ui");
        assert!(ja_ui.contains("data-ui-section=\"quickstart\""));
        assert!(ja_ui.contains("data-vmux-command-palette"));
        assert!(ja_ui.contains("data-vmux-kanban-board"));

        let paths = all_static_paths();
        assert!(paths.contains(&"/products".to_string()));
        assert!(paths.contains(&"/sdk".to_string()));
        assert!(paths.contains(&"/framework".to_string()));
        assert!(paths.contains(&"/ui".to_string()));
        assert!(paths.contains(&"/ja".to_string()));
        assert!(paths.contains(&"/ja/products".to_string()));
        assert!(paths.contains(&"/ja/sdk".to_string()));
        assert!(paths.contains(&"/ja/framework".to_string()));
        assert!(paths.contains(&"/ja/ui".to_string()));
        assert!(paths.contains(&"/ui/desktop".to_string()));
        assert!(paths.contains(&"/ja/ui/desktop".to_string()));
        assert!(paths.contains(&"/zh-hans/features".to_string()));
        assert!(paths.contains(&"/pt-br/use-cases".to_string()));
        assert_eq!(paths.len(), 12 + 14 * 10);
        let desktop_ui = render_route("/ui/desktop");
        assert!(desktop_ui.contains("data-desktop-qa-specimen=\"side-sheet-light\""));
        assert!(desktop_ui.contains("data-desktop-qa-specimen=\"side-sheet-dark\""));
    }

    fn extract_attr_values(html: &str, attr: &str) -> Vec<String> {
        let needle = format!("{attr}=\"");
        let mut out = Vec::new();
        let mut cursor = html;
        while let Some(pos) = cursor.find(&needle) {
            let rest = &cursor[pos + needle.len()..];
            let Some(end) = rest.find('"') else {
                break;
            };
            out.push(rest[..end].to_string());
            cursor = &rest[end + 1..];
        }
        out
    }

    #[test]
    fn sidebar_index_order_matches_page_content_order_on_all_doc_pages() {
        for (path, section_attr, min_count) in [
            ("/products", "data-product", 2usize),
            ("/features", "data-feature", 29usize),
            ("/use-cases", "data-use-case", 9usize),
            ("/sdk", "data-framework", 12usize),
            ("/ui", "data-ui-section", 20usize),
        ] {
            let html = render_route(path);
            assert!(
                html.contains("data-mobile-section-nav"),
                "{path} missing mobile/tablet collapsible section navigation"
            );
            let aside_start = html
                .find("<aside")
                .unwrap_or_else(|| panic!("{path} missing <aside>"));
            let aside_end = html[aside_start..]
                .find("</aside>")
                .map(|rel| aside_start + rel)
                .unwrap_or_else(|| panic!("{path} missing </aside>"));
            let aside_html = &html[aside_start..aside_end];
            let sidebar_slugs = extract_attr_values(aside_html, "data-sidebar-slug");
            let sidebar_hrefs: Vec<String> = extract_attr_values(aside_html, "href")
                .into_iter()
                .filter_map(|href| href.strip_prefix('#').map(str::to_string))
                .collect();
            let content_slugs = extract_attr_values(&html[aside_end..], section_attr);
            assert!(
                sidebar_slugs.len() >= min_count,
                "{path} expected at least {min_count} sidebar entries, got {}",
                sidebar_slugs.len()
            );
            assert_eq!(
                sidebar_slugs, sidebar_hrefs,
                "{path} sidebar data-sidebar-slug and href anchors must match"
            );
            assert_eq!(
                sidebar_slugs, content_slugs,
                "{path} sidebar index order must strictly match page content section order"
            );
        }
    }

    #[test]
    fn ui_catalog_toast_action_copy_groups_locale_links_and_sitemap_parity() {
        let ui_html = render_route("/ui");
        assert!(
            ui_html.contains("Logs"),
            "/ui ToastStack showcase must wire on_action so the Logs button renders"
        );
        let sdk_html = render_route("/sdk");
        assert!(
            !sdk_html.contains("class=\"code-surface overflow-hidden")
                && !sdk_html.contains("class=\"code-surface border-b"),
            "/sdk code-surface containers holding CopyButton must include group"
        );
        let ja_ui_label =
            crate::site::related_link_label_for(Locale::Ja, "/ui", "Component gallery");
        assert_ne!(
            ja_ui_label, "Component gallery",
            "localized /ui related link must resolve in Japanese"
        );
        assert!(
            Locale::EnUs.lookup("lg-space-see-desc").contains("⌘⇧S"),
            "layout guide Side Sheet shortcut must use ⌘⇧S"
        );
        let sitemap = include_str!("../public/sitemap.xml");
        assert!(sitemap.contains("<loc>https://vmux.ai/ui</loc>"));
        assert!(sitemap.contains("<loc>https://vmux.ai/ja/ui</loc>"));
        assert!(
            ui_html.contains("tabindex=\"0\"") && ui_html.contains("@vmux-ai/vmux"),
            "/ui HoverCard trigger must be keyboard-focusable"
        );
        let features_html = render_route("/features");
        assert!(
            features_html.contains("Command Bar")
                && !features_html.contains("Address-bar Agent Toolbar")
                && !features_html
                    .to_ascii_lowercase()
                    .contains("slash workflow")
                && !features_html.contains("/workflows..."),
            "/features must reflect #1908/#1921 updated Skills copy and removed Agent Toolbar"
        );
        assert!(
            ui_html.contains("ansi=true"),
            "/ui MenuSubmenu showcase must wire live checkbox state into Export view submenu"
        );
    }
}
