use dioxus::prelude::*;

use crate::Route;
use crate::i18n::{current_locale, localize_href, t};
use crate::markdown::MarkdownContent;
use crate::sdk::CodeBlock;
use crate::sidebar::DocSidebar;
use crate::site::{CopyButton, GITHUB_URL, SiteFooter, SiteNav};

use super::catalog::{SdkCrateEntry, crates_sidebar_group, find_crate, sdk_guide_sidebar_group};
use super::catalog_view::CrateCapabilityBadges;

#[component]
pub fn SdkCrateDetail(slug: String) -> Element {
    let locale = current_locale();
    let entry = find_crate(&slug);
    let sidebar_sections = vec![
        sdk_guide_sidebar_group(locale),
        crates_sidebar_group(locale, entry.map(|c| c.name), false, true),
    ];

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: t("sdk-crates-nav-all").to_string(),
                        groups: Vec::new(),
                        active_slug: String::new(),
                        on_select: move |_| {},
                        extra_sections: sidebar_sections,
                    }

                    div { class: "min-w-0 py-10 sm:py-12",
                        if let Some(crate_entry) = entry {
                            CrateDetailBody { entry: crate_entry }
                        } else {
                            CrateNotFound { slug }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn CrateNotFound(slug: String) -> Element {
    let locale = current_locale();
    rsx! {
        div { class: "rounded-2xl border border-border bg-surface/55 p-8 text-center",
            p { class: "font-mono text-xs text-text-faint", "{slug}" }
            h1 { class: "mt-2 text-2xl font-semibold text-text",
                "{t(\"sdk-crates-not-found-title\")}"
            }
            p { class: "mx-auto mt-2 max-w-md text-sm text-text-muted",
                "{t(\"sdk-crates-not-found-desc\")}"
            }
            Link {
                class: "action-spring mt-6 inline-flex items-center rounded-full border border-border-strong bg-bg px-4 py-2 text-xs font-medium text-text no-underline hover:bg-surface",
                to: Route::sdk_crates(locale),
                "← {t(\"sdk-crates-back-to-catalog\")}"
            }
        }
    }
}

#[component]
fn CrateDetailBody(entry: &'static SdkCrateEntry) -> Element {
    let locale = current_locale();
    let github_tree_url = format!("{GITHUB_URL}/tree/main/{}", entry.dir);
    let crates_io_url = format!("https://crates.io/crates/{}", entry.name);
    let docs_rs_url = format!("https://docs.rs/{}", entry.name);
    let has_api = !entry.plugins.is_empty()
        || !entry.components.is_empty()
        || !entry.resources.is_empty()
        || !entry.messages.is_empty()
        || !entry.events.is_empty()
        || !entry.ui_states.is_empty();

    rsx! {
        article { "data-sdk-crate-detail": "{entry.name}", class: "divide-y divide-border",
            header { class: "pb-8",
                nav { aria_label: "Breadcrumb", class: "flex flex-wrap items-center gap-2 font-mono text-xs text-text-faint",
                    Link {
                        class: "text-text-faint no-underline hover:text-text",
                        to: Route::sdk(locale),
                        "{t(\"nav-framework\")}"
                    }
                    span { "/" }
                    Link {
                        class: "text-text-faint no-underline hover:text-text",
                        to: Route::sdk_crates(locale),
                        "{t(\"sdk-crates-nav-group\")}"
                    }
                    span { "/" }
                    span { class: "text-text", "{entry.name}" }
                }

                div { class: "mt-4 flex flex-wrap items-center gap-3",
                    h1 { class: "font-mono text-3xl font-semibold tracking-[-0.02em] text-text sm:text-4xl",
                        "{entry.name}"
                    }
                    span { class: "rounded-full border border-border bg-surface/60 px-2.5 py-0.5 font-mono text-xs text-text-muted",
                        "{entry.license}"
                    }
                    span { class: "rounded-full bg-text/[0.06] px-2.5 py-0.5 font-mono text-xs text-text-faint",
                        "{t(\"sdk-crates-depth-label\")} {entry.sdk_depth}"
                    }
                    if !entry.in_sdk_closure {
                        span { class: "rounded-full border border-border bg-surface/60 px-2.5 py-0.5 font-mono text-xs text-text-faint",
                            "{t(\"sdk-crates-closure-optional\")}"
                        }
                    }
                }

                p { class: "mt-3 max-w-3xl text-base leading-relaxed text-text-muted",
                    "{entry.description}"
                }

                div { class: "mt-4 flex flex-wrap items-center justify-between gap-3",
                    div { class: "flex flex-wrap items-center gap-2",
                        span { class: "rounded-md border border-border bg-surface/60 px-2 py-0.5 font-mono text-[11px] text-text-muted",
                            "{t(entry.category.i18n_key())}"
                        }
                        CrateCapabilityBadges { entry }
                    }
                    div { class: "flex flex-wrap items-center gap-2 text-xs",
                        a {
                            class: "action-spring inline-flex items-center gap-1 rounded-full border border-border bg-surface/60 px-3 py-1 font-medium text-text-muted no-underline hover:border-border-strong hover:text-text",
                            href: "{github_tree_url}",
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "{t(\"sdk-crates-link-source\")} ↗"
                        }
                        a {
                            class: "action-spring inline-flex items-center gap-1 rounded-full border border-border bg-surface/60 px-3 py-1 font-medium text-text-muted no-underline hover:border-border-strong hover:text-text",
                            href: "{crates_io_url}",
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "{t(\"sdk-crates-link-crates-io\")} ↗"
                        }
                        a {
                            class: "action-spring inline-flex items-center gap-1 rounded-full border border-border bg-surface/60 px-3 py-1 font-medium text-text-muted no-underline hover:border-border-strong hover:text-text",
                            href: "{docs_rs_url}",
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "{t(\"sdk-crates-link-docs-rs\")} ↗"
                        }
                    }
                }
            }

            InstallSection { entry }

            if let Some(readme) = entry.readme {
                section { class: "py-8",
                    h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                        "{t(\"sdk-crates-readme-title\")}"
                    }
                    div { class: "mt-4",
                        MarkdownContent { source: readme.to_string(), skip_title: true }
                    }
                }
            }

            FeaturesSection { entry }
            DependencyGraphSection { entry }

            if has_api {
                ApiSurfaceSection { entry }
            }

            if let Some((path, source)) = entry.example {
                section { class: "py-8",
                    div { class: "flex flex-wrap items-center justify-between gap-2",
                        h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                            "{t(\"sdk-crates-example-title\")}"
                        }
                        a {
                            class: "font-mono text-xs text-link no-underline hover:text-link-hover",
                            href: "{GITHUB_URL}/blob/main/{path}",
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "{path} ↗"
                        }
                    }
                    div { class: "mt-4",
                        CodeBlock {
                            label: path.to_string(),
                            lang: "rust".to_string(),
                            code: source.to_string(),
                            toast: t("toast-code-copied").to_string(),
                        }
                    }
                }
            }

            if let Some(ui_href) = entry.ui_preview_href {
                section { class: "py-8",
                    div { class: "flex flex-wrap items-center justify-between gap-4 rounded-xl border border-border bg-surface/55 p-5",
                        div { class: "min-w-0 flex-1",
                            p { class: "text-sm font-semibold text-text",
                                "{t(\"sdk-crates-ui-preview-title\")}"
                            }
                            p { class: "mt-1 text-xs leading-relaxed text-text-muted",
                                "{t(\"sdk-crates-ui-preview-desc\")}"
                            }
                        }
                        a {
                            class: "vmux-primary-action action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full px-4 py-2 text-xs font-medium no-underline hover:-translate-y-0.5",
                            href: "{localize_href(ui_href)}",
                            "{t(\"sdk-crates-ui-preview-cta\")} →"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn InstallSection(entry: &'static SdkCrateEntry) -> Element {
    let direct_cmd = format!("cargo add {}", entry.name);
    let facade_cmd = if entry.name == "vmux_sdk" {
        Some("cargo add vmux_sdk --features desktop".to_string())
    } else {
        entry
            .sdk_feature
            .map(|feat| format!("cargo add vmux_sdk --features {feat}"))
    };

    rsx! {
        section { class: "py-8",
            h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                "{t(\"sdk-crates-install-title\")}"
            }
            div { class: "mt-4 grid gap-3 sm:grid-cols-2",
                if let Some(cmd) = facade_cmd {
                    InstallCommandBox {
                        label: t("sdk-crates-install-via-sdk").to_string(),
                        command: cmd,
                    }
                }
                InstallCommandBox {
                    label: t("sdk-crates-install-direct").to_string(),
                    command: direct_cmd,
                }
            }
        }
    }
}

#[component]
fn InstallCommandBox(label: String, command: String) -> Element {
    rsx! {
        div { class: "rounded-xl border border-border bg-surface/55 p-3.5",
            p { class: "font-mono text-[11px] text-text-faint", "{label}" }
            div { class: "code-surface group mt-2 flex items-center justify-between gap-2 rounded-lg border px-3 py-2",
                div { class: "flex min-w-0 flex-1 items-center gap-2 font-mono text-xs",
                    span { class: "select-none text-white/40", "$" }
                    code { class: "min-w-0 truncate text-[#f0f3f7]", "{command}" }
                }
                CopyButton {
                    text: command,
                    toast_message: t("toast-command-copied").to_string(),
                    dark_surface: true,
                }
            }
        }
    }
}

#[component]
fn FeaturesSection(entry: &'static SdkCrateEntry) -> Element {
    rsx! {
        section { class: "py-8",
            h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                "{t(\"sdk-crates-features-title\")}"
            }
            if entry.features.is_empty() {
                p { class: "mt-3 text-sm text-text-muted",
                    "{t(\"sdk-crates-features-none\")}"
                }
            } else {
                div { class: "mt-4 overflow-x-auto rounded-xl border border-border",
                    table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                        thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                            tr {
                                th { class: "px-4 py-2.5 font-medium", "{t(\"sdk-crates-features-col-name\")}" }
                                th { class: "px-4 py-2.5 font-medium", "{t(\"sdk-crates-features-col-enables\")}" }
                            }
                        }
                        tbody { class: "divide-y divide-border",
                            for feat in entry.features {
                                tr { key: "{feat.name}", class: "bg-bg/40",
                                    td { class: "whitespace-nowrap px-4 py-2.5 align-top font-mono text-xs font-medium text-text",
                                        "{feat.name}"
                                    }
                                    td { class: "px-4 py-2.5",
                                        if feat.enables.is_empty() {
                                            span { class: "font-mono text-xs text-text-faint", "—" }
                                        } else {
                                            div { class: "flex flex-wrap gap-1.5",
                                                for item in feat.enables {
                                                    code {
                                                        key: "{item}",
                                                        class: "rounded-md border border-border/80 bg-text/[0.04] px-1.5 py-0.5 font-mono text-[11px] text-text-muted",
                                                        "{item}"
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
            }
        }
    }
}

#[component]
fn DependencyGraphSection(entry: &'static SdkCrateEntry) -> Element {
    rsx! {
        section { class: "py-8",
            h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                "{t(\"sdk-crates-deps-title\")}"
            }
            div { class: "mt-4 grid gap-4 sm:grid-cols-2",
                DependencyPillGroup {
                    title: format!("{} ({})", t("sdk-crates-depends-on"), entry.depends_on.len()),
                    crates: entry.depends_on.to_vec(),
                    empty_label: t("sdk-crates-deps-none").to_string(),
                }
                DependencyPillGroup {
                    title: format!("{} ({})", t("sdk-crates-used-by"), entry.used_by.len()),
                    crates: entry.used_by.to_vec(),
                    empty_label: t("sdk-crates-used-by-none").to_string(),
                }
            }
        }
    }
}

#[component]
fn DependencyPillGroup(title: String, crates: Vec<&'static str>, empty_label: String) -> Element {
    let locale = current_locale();
    rsx! {
        div { class: "rounded-xl border border-border bg-surface/55 p-4",
            p { class: "font-mono text-[11px] uppercase tracking-[0.1em] text-text-faint",
                "{title}"
            }
            if crates.is_empty() {
                p { class: "mt-2.5 text-xs text-text-muted", "{empty_label}" }
            } else {
                div { class: "mt-3 flex flex-wrap gap-1.5",
                    for dep_name in crates {
                        {
                            let dep_depth = find_crate(dep_name).map(|c| c.sdk_depth).unwrap_or(0);
                            rsx! {
                                Link {
                                    key: "{dep_name}",
                                    to: Route::sdk_crate_detail(locale, dep_name),
                                    class: "action-spring inline-flex items-center gap-1.5 rounded-lg border border-border bg-bg px-2.5 py-1 font-mono text-xs text-text no-underline hover:border-border-strong hover:text-link",
                                    span { "{dep_name}" }
                                    span { class: "text-[10px] text-text-faint", "d{dep_depth}" }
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
fn ApiSurfaceSection(entry: &'static SdkCrateEntry) -> Element {
    let groups: [(&'static str, &'static [&'static str]); 6] = [
        ("sdk-crates-api-plugins", entry.plugins),
        ("sdk-crates-api-components", entry.components),
        ("sdk-crates-api-resources", entry.resources),
        ("sdk-crates-api-messages", entry.messages),
        ("sdk-crates-api-events", entry.events),
        ("sdk-crates-api-ui-states", entry.ui_states),
    ];

    rsx! {
        section { class: "py-8",
            h2 { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                "{t(\"sdk-crates-api-title\")}"
            }
            div { class: "mt-4 space-y-4",
                for (label_key, symbols) in groups {
                    if !symbols.is_empty() {
                        div { key: "{label_key}", class: "rounded-xl border border-border bg-surface/55 p-4",
                            p { class: "font-mono text-[11px] uppercase tracking-[0.1em] text-text-faint",
                                "{t(label_key)} ({symbols.len()})"
                            }
                            div { class: "mt-2.5 flex flex-wrap gap-1.5",
                                for sym in symbols {
                                    code {
                                        key: "{sym}",
                                        class: "rounded-md border border-border/80 bg-bg px-2 py-0.5 font-mono text-xs text-text",
                                        "{sym}"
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
