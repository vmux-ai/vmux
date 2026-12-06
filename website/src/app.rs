use dioxus::prelude::*;
use dioxus_primitives::toast::ToastProvider;

use crate::{docs, features, framework, icons, landing, legal, markdown, site, use_cases};

const PRODUCT_TITLE: &str = "Vmux — Browser + Agent + Harness";
const PRODUCT_DESCRIPTION: &str = "Vmux is Browser + Agent + Harness in one open-source Rust workspace: a Chromium browser, any ACP agent, and a harness built around your work—starting with programming and expanding to everyday and creative tasks.";
const USE_CASES_TITLE: &str = "Vmux Use Cases — Get sh*t done";
const USE_CASES_DESCRIPTION: &str = "See how Vmux combines live Chromium pages, any ACP agent, and native workspace tools for software engineering, travel planning, shopping research, and cooking.";
const FEATURES_TITLE: &str = "Vmux Features — How Vmux works";
const FEATURES_DESCRIPTION: &str = "Layout, Chromium browser, 3-tier Knowledge notes, any ACP agent, native Code & Git, and built-in Linux VM.";
const FRAMEWORK_TITLE: &str = "Vmux Framework — Cross-platform Rust, made easy";
const FRAMEWORK_DESCRIPTION: &str = "Build Desktop, Web, TUI, Mobile, and Service apps on one Bevy ECS + Dioxus core with MIT / Apache-2.0 SDK crates.";
const DOCS_TITLE: &str = "Vmux Docs";
const DOCS_DESCRIPTION: &str =
    "Product guides, workflows, architecture, and Vmux Framework documentation.";
const SITE_URL: &str = "https://vmux.ai/";
const USE_CASES_URL: &str = "https://vmux.ai/use-cases";
const FEATURES_URL: &str = "https://vmux.ai/features";
const FRAMEWORK_URL: &str = "https://vmux.ai/framework";
const DOCS_URL: &str = "https://vmux.ai/docs";
const PRIVACY_URL: &str = "https://vmux.ai/privacy";
const SUPPORT_URL: &str = "https://vmux.ai/support";
const OG_IMAGE: &str = "https://vmux.ai/og.png";

#[component]
pub fn App() -> Element {
    let _ = crate::i18n::provide_locale();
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
    #[route("/features")]
    FeaturesPage {},
    #[route("/dx")]
    DxPage {},
    #[route("/framework")]
    FrameworkPage {},
    #[route("/privacy")]
    PrivacyPage {},
    #[route("/support")]
    SupportPage {},
    #[layout(DocsLayout)]
        #[route("/docs")]
        DocsIndex {},
        #[route("/docs/:slug")]
        DocPage { slug: String },
}

#[server(endpoint = "static_routes", output = server_fn::codec::Json)]
async fn static_routes() -> Result<Vec<String>, ServerFnError> {
    let mut routes = vec![
        "/".to_string(),
        "/_home".to_string(),
        "/use-cases".to_string(),
        "/features".to_string(),
        "/dx".to_string(),
        "/framework".to_string(),
        "/privacy".to_string(),
        "/support".to_string(),
        "/docs".to_string(),
    ];
    routes.extend(docs::DOCS.iter().map(|doc| format!("/docs/{}", doc.slug)));
    Ok(routes)
}

#[component]
fn Metadata(title: String, description: String, keywords: String, url: String) -> Element {
    rsx! {
        document::Title { "{title}" }
        document::Link { rel: "canonical", href: "{url}" }
        document::Meta { name: "description", content: "{description}" }
        document::Meta { name: "keywords", content: "{keywords}" }
        document::Meta { property: "og:type", content: "website" }
        document::Meta { property: "og:site_name", content: "Vmux" }
        document::Meta { property: "og:url", content: "{url}" }
        document::Meta { property: "og:title", content: "{title}" }
        document::Meta { property: "og:description", content: "{description}" }
        document::Meta { property: "og:image", content: OG_IMAGE }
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

#[component]
fn Home() -> Element {
    rsx! {
        Metadata {
            title: PRODUCT_TITLE.to_string(),
            description: PRODUCT_DESCRIPTION.to_string(),
            keywords: "vmux, browser, agent, harness, chromium, ACP agents, editor, terminal, rust, open source".to_string(),
            url: SITE_URL.to_string(),
        }
        landing::Landing {}
    }
}

#[component]
fn HomeStatic() -> Element {
    rsx! {
        Metadata {
            title: PRODUCT_TITLE.to_string(),
            description: PRODUCT_DESCRIPTION.to_string(),
            keywords: "vmux, browser, agent, harness, chromium, ACP agents, editor, terminal, rust, open source".to_string(),
            url: SITE_URL.to_string(),
        }
        landing::Landing {}
    }
}

#[component]
fn UseCasesPage() -> Element {
    rsx! {
        Metadata {
            title: USE_CASES_TITLE.to_string(),
            description: USE_CASES_DESCRIPTION.to_string(),
            keywords: "vmux use cases, browser, ACP agents, code editor, terminal, workflows".to_string(),
            url: USE_CASES_URL.to_string(),
        }
        use_cases::UseCases {}
    }
}

#[component]
fn FeaturesPage() -> Element {
    rsx! {
        Metadata {
            title: FEATURES_TITLE.to_string(),
            description: FEATURES_DESCRIPTION.to_string(),
            keywords: "vmux features, layout, spaces, browser, knowledge notes, ACP agents, code editor, linux vm".to_string(),
            url: FEATURES_URL.to_string(),
        }
        features::Features {}
    }
}

#[component]
fn FrameworkPage() -> Element {
    rsx! {
        Metadata {
            title: FRAMEWORK_TITLE.to_string(),
            description: FRAMEWORK_DESCRIPTION.to_string(),
            keywords: "vmux framework, rust gui, bevy ecs, dioxus, cross-platform, MIT, Apache-2.0".to_string(),
            url: FRAMEWORK_URL.to_string(),
        }
        framework::Framework {}
    }
}

#[component]
fn DxPage() -> Element {
    rsx! { FrameworkPage {} }
}

#[component]
fn PrivacyPage() -> Element {
    rsx! {
        Metadata {
            title: "Privacy Policy — Vmux".to_string(),
            description: "How Vmux Desktop, the Vmux iOS companion app, and the encrypted QUIC relay handle your data.".to_string(),
            keywords: "Vmux privacy policy, QUIC relay, end-to-end encryption, local-first".to_string(),
            url: PRIVACY_URL.to_string(),
        }
        legal::Privacy {}
    }
}

#[component]
fn SupportPage() -> Element {
    rsx! {
        Metadata {
            title: "Support — Vmux".to_string(),
            description: "Help, documentation, issue tracking, and security contact channels for Vmux Desktop and iOS.".to_string(),
            keywords: "Vmux support, help, iOS companion, GitHub issues".to_string(),
            url: SUPPORT_URL.to_string(),
        }
        legal::Support {}
    }
}

#[component]
fn DocsLayout() -> Element {
    let route = use_route::<Route>();
    let canonical_url = match &route {
        Route::DocPage { slug } => format!("{DOCS_URL}/{slug}"),
        _ => DOCS_URL.to_string(),
    };
    let active_slug = match route {
        Route::DocPage { slug } => slug,
        Route::DocsIndex {} => "getting-things-done".to_string(),
        _ => String::new(),
    };
    let active_heading = use_signal(String::new);
    let mut mobile_nav_open = use_signal(|| false);
    let mobile_slug = active_slug.clone();

    use_effect(use_reactive!(|mobile_slug| {
        let _ = &mobile_slug;
        mobile_nav_open.set(false);
    }));

    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        spy::setup(active_heading);
    });

    rsx! {
        Metadata {
            title: DOCS_TITLE.to_string(),
            description: DOCS_DESCRIPTION.to_string(),
            keywords: "vmux docs, UX, DX, Bevy ECS, Dioxus, Vmux Framework".to_string(),
            url: canonical_url,
        }
        div { class: "flex min-h-screen flex-col bg-bg text-text",
            site::SiteNav {}
            div { class: "mx-auto mt-3 flex w-full max-w-6xl flex-1 border-t border-border/60 sm:mt-4",
                nav { class: "scrollbar-hidden sticky top-20 hidden max-h-[calc(100vh-5rem)] w-64 shrink-0 self-start overflow-y-auto border-r border-border px-3 py-6 md:block",
                    Sidebar { active_slug: active_slug.clone(), active_heading }
                }
                main {
                    id: "doc-main",
                    class: "min-w-0 flex-1 px-6 py-8 sm:px-10",
                    div { class: "mb-6 overflow-hidden rounded-xl border border-border bg-surface/80 backdrop-blur-sm md:hidden",
                        button {
                            r#type: "button",
                            aria_expanded: "{mobile_nav_open()}",
                            class: "action-spring flex w-full items-center justify-between px-4 py-3 text-left text-sm font-medium text-text hover:bg-surface-hover/60 active:scale-[0.99]",
                            onclick: move |_| mobile_nav_open.toggle(),
                            span { "Documentation menu" }
                            span { class: "inline-flex items-center gap-1.5 font-mono text-xs text-text-faint",
                                if mobile_nav_open() { "Close" } else { "Open" }
                                svg {
                                    class: if mobile_nav_open() { "h-3.5 w-3.5 rotate-180 transition-transform duration-200" } else { "h-3.5 w-3.5 transition-transform duration-200" },
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    path { d: "m6 9 6 6 6-6" }
                                }
                            }
                        }
                        if mobile_nav_open() {
                            div { class: "animate-panel-reveal border-t border-border px-2 py-3",
                                Sidebar { active_slug: active_slug.clone(), active_heading }
                            }
                        }
                    }
                    article { class: "mx-auto max-w-3xl pb-24 sm:pb-32",
                        Outlet::<Route> {}
                    }
                }
            }
        }
    }
}

#[component]
fn Sidebar(active_slug: String, active_heading: Signal<String>) -> Element {
    rsx! {
        for (group, _) in docs::Doc::groups() {
            div { class: "mt-6 border-t border-border/80 pt-6 first:mt-0 first:border-t-0 first:pt-0",
                div { class: "mb-3 flex items-center gap-2 px-3 font-mono text-xs font-semibold uppercase tracking-[0.14em] text-text-muted",
                    span { class: "h-1.5 w-1.5 rounded-full bg-[linear-gradient(135deg,var(--primary-action-start),var(--primary-action-middle),var(--primary-action-end))]" }
                    "{group}"
                }
                for (section, idxs) in docs::Doc::sections(group) {
                    div { class: "mt-4 first:mt-0",
                        div { class: "mb-1.5 px-3 text-[11px] font-semibold uppercase tracking-[0.09em] text-text-faint",
                            "{section}"
                        }
                        div { class: "space-y-0.5",
                            for i in idxs {
                                Link {
                                    class: "action-spring group flex items-center gap-2.5 rounded-r-md border-l-2 border-transparent py-1.5 pl-3.5 pr-3 text-sm text-text-muted no-underline hover:border-border-strong hover:bg-surface/80 hover:text-text active:scale-[0.99]",
                                    active_class: "!border-primary bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_18%,transparent),color-mix(in_oklab,var(--primary-action-middle)_18%,transparent),color-mix(in_oklab,var(--primary-action-end)_18%,transparent))] font-medium text-text",
                                    to: Route::DocPage { slug: docs::DOCS[i].slug.to_string() },
                                    icons::DocIcon { slug: docs::DOCS[i].slug.to_string() }
                                    span { class: "truncate", "{docs::DOCS[i].title}" }
                                }
                                if docs::DOCS[i].slug == active_slug {
                                    Toc {
                                        content: docs::DOCS[i].content.to_string(),
                                        active_heading,
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Toc(content: String, mut active_heading: Signal<String>) -> Element {
    let headings = markdown::headings(&content);
    if headings.is_empty() {
        return rsx! {};
    }
    let current = active_heading();
    let effective = if headings.iter().any(|heading| heading.id == current) {
        current
    } else {
        headings[0].id.clone()
    };
    rsx! {
        div { class: "mb-2 ml-4 mt-1.5 border-l border-border-strong/70",
            for heading in headings {
                TocItem {
                    id: heading.id.clone(),
                    text: heading.text.clone(),
                    level: heading.level,
                    active: heading.id == effective,
                    on_select: move |target: String| {
                        active_heading.set(target.clone());
                        #[cfg(target_arch = "wasm32")]
                        spy::pin_heading(&target);
                    },
                }
            }
        }
    }
}

#[component]
fn TocItem(
    id: String,
    text: String,
    level: u8,
    active: bool,
    on_select: EventHandler<String>,
) -> Element {
    let indent = if level >= 3 { "pl-6" } else { "pl-3" };
    let color = if active {
        "-ml-px border-l-2 border-primary font-medium text-primary"
    } else {
        "-ml-px border-l-2 border-transparent text-text-muted/85 hover:border-border-strong hover:text-text"
    };
    let class = format!(
        "block truncate py-1 pr-2 text-xs no-underline transition-all duration-150 {indent} {color}"
    );
    let target_id = id.clone();
    rsx! {
        a {
            class: "{class}",
            href: "#{id}",
            onclick: move |_| on_select.call(target_id.clone()),
            "{text}"
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod spy {
    use std::cell::Cell;

    use dioxus::prelude::*;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::JsValue;
    use wasm_bindgen::prelude::Closure;

    thread_local! {
        static PIN_GENERATION: Cell<u64> = const { Cell::new(0) };
        static PINNED: Cell<bool> = const { Cell::new(false) };
    }

    pub fn pin_heading(id: &str) {
        let generation = PIN_GENERATION.with(|slot| {
            let next = slot.get().wrapping_add(1);
            slot.set(next);
            next
        });
        PINNED.with(|pinned| pinned.set(true));
        if let Some(window) = web_sys::window()
            && let Ok(history) = window.history()
        {
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&format!("#{id}")));
        }
        crate::hooks::schedule_after_ms(750, move || {
            let current = PIN_GENERATION.with(Cell::get);
            if current == generation {
                PINNED.with(|pinned| pinned.set(false));
            }
        });
    }

    pub fn setup(mut active: Signal<String>) {
        super::scroll_doc_position();
        let Some(window) = web_sys::window() else {
            return;
        };
        let Some(document) = window.document() else {
            return;
        };
        let Some(main) = document.get_element_by_id("doc-main") else {
            return;
        };
        let scope = main.clone();
        let update_window = window.clone();
        let mut update = move || {
            if PINNED.with(Cell::get) {
                return;
            }
            let Ok(list) = scope.query_selector_all("h2[id], h3[id]") else {
                return;
            };
            let viewport_height = update_window
                .inner_height()
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(800.0);
            let line = viewport_height * 0.3;
            let mut current = String::new();
            for index in 0..list.length() {
                if let Some(element) = list
                    .item(index)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                    && element.get_bounding_client_rect().top() <= line
                {
                    current = element.id();
                }
            }
            if current.is_empty()
                && list.length() > 0
                && let Some(element) = list
                    .item(0)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
            {
                current = element.id();
            }
            if current.is_empty() || *active.peek() == current {
                return;
            }
            active.set(current);
        };
        update();
        let unpin = Closure::<dyn FnMut()>::new(move || {
            PINNED.with(|pinned| pinned.set(false));
        });
        let _ = window.add_event_listener_with_callback("wheel", unpin.as_ref().unchecked_ref());
        let _ =
            window.add_event_listener_with_callback("touchmove", unpin.as_ref().unchecked_ref());
        unpin.forget();
        let callback = Closure::<dyn FnMut()>::new(update);
        let _ =
            window.add_event_listener_with_callback("scroll", callback.as_ref().unchecked_ref());
        callback.forget();
    }
}

#[component]
fn DocsIndex() -> Element {
    use_effect(|| {
        #[cfg(target_arch = "wasm32")]
        scroll_doc_position();
    });
    rsx! { DocBody { slug: "getting-things-done".to_string() } }
}

#[component]
fn DocPage(slug: String) -> Element {
    let reactive_slug = slug.clone();
    use_effect(use_reactive!(|reactive_slug| {
        let _ = &reactive_slug;
        #[cfg(target_arch = "wasm32")]
        scroll_doc_position();
    }));
    rsx! { DocBody { slug } }
}

#[cfg(target_arch = "wasm32")]
fn scroll_doc_position() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let Some(main) = document.get_element_by_id("doc-main") else {
        return;
    };
    let hash = window.location().hash().unwrap_or_default();
    if let Some(id) = hash.strip_prefix('#')
        && let Some(target) = document.get_element_by_id(id)
        && main.contains(Some(&target))
    {
        target.scroll_into_view();
        return;
    }
    window.scroll_to_with_x_and_y(0.0, 0.0);
}

#[component]
fn DocBody(slug: String) -> Element {
    match docs::Doc::find(&slug) {
        Some(doc) => {
            let (previous, next) = docs::Doc::neighbors(doc.slug);
            rsx! {
                markdown::Markdown { content: doc.content.to_string() }
                nav { class: "mt-16 grid grid-cols-2 gap-4 border-t border-border pt-8",
                    if let Some(previous) = previous {
                        Link {
                            class: "action-spring group flex flex-col gap-1 rounded-xl border border-border bg-surface/40 px-4 py-3.5 no-underline hover:-translate-y-0.5 hover:border-border-strong hover:bg-surface/85 active:translate-y-0 active:scale-[0.98]",
                            to: Route::DocPage { slug: previous.slug.to_string() },
                            span { class: "inline-flex items-center gap-1 text-xs text-text-faint",
                                span { class: "inline-block transition-transform duration-200 group-hover:-translate-x-1", "←" }
                                "{crate::i18n::t(\"docs-previous\")}"
                            }
                            span { class: "text-sm font-medium text-text transition-colors duration-150 group-hover:text-link", "{previous.title}" }
                        }
                    } else {
                        span {}
                    }
                    if let Some(next) = next {
                        Link {
                            class: "action-spring group col-start-2 flex flex-col items-end gap-1 rounded-xl border border-border bg-surface/40 px-4 py-3.5 text-right no-underline hover:-translate-y-0.5 hover:border-border-strong hover:bg-surface/85 active:translate-y-0 active:scale-[0.98]",
                            to: Route::DocPage { slug: next.slug.to_string() },
                            span { class: "inline-flex items-center gap-1 text-xs text-text-faint",
                                "{crate::i18n::t(\"docs-next\")}"
                                span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                            }
                            span { class: "text-sm font-medium text-text transition-colors duration-150 group-hover:text-link", "{next.title}" }
                        }
                    }
                }
            }
        }
        None => rsx! {
            div { class: "py-12 text-center text-text-muted",
                h1 { class: "mb-2 text-2xl font-semibold text-text", "Not found" }
                p { class: "mb-4", "No doc named \"{slug}\"." }
                Link { class: "text-link underline", to: Route::DocsIndex {}, "Back to docs" }
            }
        },
    }
}
