use std::fmt::{self, Display, Formatter};

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page::PageShell;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

use super::json::JsonBodyView;
use crate::explorer::{
    HttpExplorerDraftRequest, HttpExplorerSendRequest, HttpExplorerTabRequest, HttpExplorerUiState,
    HttpHistoryRow, HttpRequestTab, HttpResponseTab,
};

const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const DEFAULT_HTTP_METHOD: &str = "GET";
const DEFAULT_HTTP_URL: &str = "http://localhost:8080/health";
const DEFAULT_HTTP_HEADERS: &str = "Accept: application/json";

const HTTP_PRESETS: [(&str, &str, &str, &str); 3] = [
    (
        "GET",
        "http://localhost:8080/health",
        "Accept: application/json",
        "",
    ),
    (
        "POST",
        "http://localhost:8080/v1/events",
        "Content-Type: application/json\nAccept: application/json",
        "{\n  \"event\": \"deploy.ready\",\n  \"region\": \"eu-west-1\"\n}",
    ),
    (
        "GET",
        "http://localhost:8080/v1/metrics",
        "Accept: application/json",
        "",
    ),
];

struct MethodTone<'a>(&'a str);

impl Display for MethodTone<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            "GET" => "bg-success/15 text-success",
            "POST" => "bg-info/15 text-info",
            "PUT" | "PATCH" => "bg-warning/15 text-warning",
            "DELETE" => "bg-destructive/15 text-destructive",
            _ => "bg-foreground/10 text-foreground",
        })
    }
}

struct StatusTone(u16);

impl Display for StatusTone {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            200..=299 => "bg-success/15 text-success",
            300..=399 => "bg-info/15 text-info",
            400..=499 => "bg-warning/15 text-warning",
            _ => "bg-destructive/15 text-destructive",
        })
    }
}

#[component]
pub fn HttpExplorerView() -> Element {
    use_theme();
    let ime = use_ime_guard();
    let ui = use_ui_state::<HttpExplorerUiState>().state;
    let state = ui.read().clone();
    let method = if state.initialized {
        state.method.clone()
    } else {
        DEFAULT_HTTP_METHOD.to_string()
    };
    let url = if state.initialized {
        state.url.clone()
    } else {
        DEFAULT_HTTP_URL.to_string()
    };
    let headers_text = if state.initialized {
        state.headers_text.clone()
    } else {
        DEFAULT_HTTP_HEADERS.to_string()
    };
    let body = if state.initialized {
        state.request_body.clone()
    } else {
        String::new()
    };
    let send_method = method.clone();
    let send_url = url.clone();
    let send_headers = headers_text.clone();
    let send_body = body.clone();
    let key_method = method.clone();
    let key_url = url.clone();
    let key_headers = headers_text.clone();
    let key_body = body.clone();
    let url_method = method.clone();
    let url_headers = headers_text.clone();
    let url_body = body.clone();
    let select_url = url.clone();
    let select_headers = headers_text.clone();
    let select_body = body.clone();
    let select_tone = MethodTone(&method);
    let hdr_method = method.clone();
    let hdr_url = url.clone();
    let hdr_body = body.clone();
    let body_method = method.clone();
    let body_url = url.clone();
    let body_headers = headers_text.clone();
    let header_count = headers_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();

    rsx! {
        PageShell {
            MasterDetailShell {
                sidebar_width: 224,
                sidebar_label: translate("explorer-http-presets"),
                detail_label: translate("explorer-http-response"),
                mobile_detail_active: true,
                sidebar: rsx! {
                    HttpSidebar { history: state.history.clone() }
                },
                detail: rsx! {
                    div { class: "@container flex min-h-0 min-w-0 flex-1 flex-col gap-3 overflow-hidden p-4",
                    div { class: "flex flex-wrap items-center gap-2 rounded-xl border border-border/70 bg-card p-1.5",
                        select {
                            value: "{method}",
                            class: "h-8 shrink-0 cursor-pointer rounded-lg px-2 font-mono text-[11px] font-semibold outline-none @xl:hidden {select_tone}",
                            onchange: move |event: FormEvent| {
                                let _ = send(&HttpExplorerDraftRequest {
                                    method: event.value(),
                                    url: select_url.clone(),
                                    headers_text: select_headers.clone(),
                                    body: select_body.clone(),
                                });
                            },
                            for verb in HTTP_METHODS {
                                option { key: "opt-{verb}", value: "{verb}", "{verb}" }
                            }
                        }
                        div { class: "hidden items-center gap-0.5 rounded-lg bg-foreground/[0.04] p-0.5 @xl:flex",
                            for verb in HTTP_METHODS {
                                {
                                    let active = method == verb;
                                    let owned = verb.to_string();
                                    let btn_url = url.clone();
                                    let btn_headers = headers_text.clone();
                                    let btn_body = body.clone();
                                    let tone = MethodTone(verb);
                                    rsx! {
                                        button {
                                            key: "{verb}",
                                            r#type: "button",
                                            class: if active {
                                                format!("cursor-pointer rounded-md px-2 py-1 font-mono text-[11px] font-semibold transition-colors {tone}")
                                            } else {
                                                "cursor-pointer rounded-md px-2 py-1 font-mono text-[11px] font-medium text-muted-foreground transition-colors hover:text-foreground".to_string()
                                            },
                                            onclick: move |_| {
                                                let _ = send(&HttpExplorerDraftRequest {
                                                    method: owned.clone(),
                                                    url: btn_url.clone(),
                                                    headers_text: btn_headers.clone(),
                                                    body: btn_body.clone(),
                                                });
                                            },
                                            "{verb}"
                                        }
                                    }
                                }
                            }
                        }
                        input {
                            r#type: "text",
                            value: "{url}",
                            placeholder: translate("explorer-http-url-placeholder"),
                            class: "h-8 min-w-0 flex-1 bg-transparent px-2 font-mono text-xs text-foreground outline-none placeholder:text-muted-foreground/60",
                            oncompositionstart: move |_| {
                                let _ = ImeComposition::from((ime, true));
                            },
                            oncompositionend: move |_| {
                                let _ = ImeComposition::from((ime, false));
                            },
                            oninput: move |event: FormEvent| {
                                let _ = send(&HttpExplorerDraftRequest {
                                    method: url_method.clone(),
                                    url: event.value(),
                                    headers_text: url_headers.clone(),
                                    body: url_body.clone(),
                                });
                            },
                            onkeydown: move |event: KeyboardEvent| {
                                if ImeKeyHandled::from((ime, &event)).0 {
                                    return;
                                }
                                if event.key() == Key::Enter
                                    && !state.loading
                                    && !key_url.trim().is_empty()
                                {
                                    event.prevent_default();
                                    let _ = send(&HttpExplorerSendRequest {
                                        method: key_method.clone(),
                                        url: key_url.clone(),
                                        headers_text: key_headers.clone(),
                                        body: key_body.clone(),
                                    });
                                }
                            },
                        }
                        Button {
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            disabled: state.loading || url.trim().is_empty(),
                            onclick: move |_| {
                                let _ = send(&HttpExplorerSendRequest {
                                    method: send_method.clone(),
                                    url: send_url.clone(),
                                    headers_text: send_headers.clone(),
                                    body: send_body.clone(),
                                });
                            },
                            {translate("explorer-http-send")}
                        }
                    }
                    div { class: "flex shrink-0 flex-col overflow-hidden rounded-xl border border-border/70 bg-card",
                        div { class: "flex items-center gap-1 border-b border-border/60 bg-foreground/[0.02] px-3 py-1.5",
                            button {
                                r#type: "button",
                                class: if state.request_tab == HttpRequestTab::Headers {
                                    "cursor-pointer rounded-md bg-foreground/[0.08] px-2 py-0.5 text-[11px] font-medium text-foreground"
                                } else {
                                    "cursor-pointer rounded-md px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                                },
                                onclick: move |_| {
                                    let _ = send(&HttpExplorerTabRequest {
                                        request_tab: Some(HttpRequestTab::Headers),
                                        response_tab: None,
                                    });
                                },
                                "{translate(\"explorer-http-tab-headers\")} ({header_count})"
                            }
                            button {
                                r#type: "button",
                                class: if state.request_tab == HttpRequestTab::Body {
                                    "cursor-pointer rounded-md bg-foreground/[0.08] px-2 py-0.5 text-[11px] font-medium text-foreground"
                                } else {
                                    "cursor-pointer rounded-md px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                                },
                                onclick: move |_| {
                                    let _ = send(&HttpExplorerTabRequest {
                                        request_tab: Some(HttpRequestTab::Body),
                                        response_tab: None,
                                    });
                                },
                                "{translate(\"explorer-http-tab-body\")}"
                            }
                        }
                        if state.request_tab == HttpRequestTab::Headers {
                            textarea {
                                value: "{headers_text}",
                                rows: header_count.clamp(1, 5) as i64,
                                placeholder: translate("explorer-http-headers-placeholder"),
                                class: "w-full resize-none bg-transparent px-3 py-2 font-mono text-xs leading-relaxed text-foreground outline-none placeholder:text-muted-foreground/60",
                                oninput: move |event: FormEvent| {
                                    let _ = send(&HttpExplorerDraftRequest {
                                        method: hdr_method.clone(),
                                        url: hdr_url.clone(),
                                        headers_text: event.value(),
                                        body: hdr_body.clone(),
                                    });
                                },
                            }
                        } else {
                            textarea {
                                value: "{body}",
                                rows: 4,
                                placeholder: translate("explorer-http-body-placeholder"),
                                class: "w-full resize-none bg-transparent p-3 font-mono text-xs leading-relaxed text-foreground outline-none placeholder:text-muted-foreground/60",
                                oninput: move |event: FormEvent| {
                                    let _ = send(&HttpExplorerDraftRequest {
                                        method: body_method.clone(),
                                        url: body_url.clone(),
                                        headers_text: body_headers.clone(),
                                        body: event.value(),
                                    });
                                },
                            }
                        }
                    }
                    if !state.error.is_empty() {
                        div { class: "rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive",
                            "{state.error}"
                        }
                    }
                    div { class: "flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-border/70 bg-card",
                        div { class: "flex items-center justify-between gap-2 border-b border-border/60 bg-foreground/[0.02] px-3 py-1.5",
                            div { class: "flex items-center gap-1.5",
                                span { class: "text-[11px] font-semibold text-foreground/90",
                                    "{translate(\"explorer-http-response\")}"
                                }
                                if let Some(code) = state.status_code {
                                    span { class: format!("rounded-md px-1.5 py-0.5 font-mono text-[10px] font-semibold {}", StatusTone(code)),
                                        "HTTP {code}"
                                    }
                                    span { class: "rounded-md bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                                        "{state.elapsed_ms} ms"
                                    }
                                    span { class: "rounded-md bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                                        "{state.response_bytes} B"
                                    }
                                }
                            }
                            div { class: "flex items-center gap-1",
                                button {
                                    r#type: "button",
                                    class: if state.response_tab == HttpResponseTab::Body {
                                        "cursor-pointer rounded-md bg-foreground/[0.08] px-2 py-0.5 text-[11px] font-medium text-foreground"
                                    } else {
                                        "cursor-pointer rounded-md px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                                    },
                                    onclick: move |_| {
                                        let _ = send(&HttpExplorerTabRequest {
                                            request_tab: None,
                                            response_tab: Some(HttpResponseTab::Body),
                                        });
                                    },
                                    "{translate(\"explorer-http-tab-body\")}"
                                }
                                button {
                                    r#type: "button",
                                    class: if state.response_tab == HttpResponseTab::Headers {
                                        "cursor-pointer rounded-md bg-foreground/[0.08] px-2 py-0.5 text-[11px] font-medium text-foreground"
                                    } else {
                                        "cursor-pointer rounded-md px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                                    },
                                    onclick: move |_| {
                                        let _ = send(&HttpExplorerTabRequest {
                                            request_tab: None,
                                            response_tab: Some(HttpResponseTab::Headers),
                                        });
                                    },
                                    "{translate(\"explorer-http-tab-headers\")}"
                                }
                                if !state.response_body.is_empty() {
                                    CopyButton {
                                        text: state.response_body.clone(),
                                        label: translate("common-copy"),
                                        class: "inline-flex h-6 cursor-pointer items-center rounded-md px-2 text-[11px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground".to_string(),
                                    }
                                }
                            }
                        }
                        if state.response_body.is_empty() && state.response_headers.is_empty() {
                            div { class: "flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-6 text-center",
                                LineIconView { icon: LineIcon::Globe, class: "size-6 text-muted-foreground/45".to_string() }
                                p { class: "max-w-xs text-xs text-muted-foreground",
                                    "{translate(\"explorer-http-empty\")}"
                                }
                            }
                        } else if state.response_tab == HttpResponseTab::Headers {
                            pre { class: "min-h-0 flex-1 overflow-auto p-3 font-mono text-xs leading-relaxed text-muted-foreground",
                                "{state.response_headers}"
                            }
                        } else {
                            JsonBodyView { body: state.response_body.clone() }
                        }
                    }
                    }
                },
            }
        }
    }
}

#[component]
fn HttpSidebar(history: Vec<HttpHistoryRow>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-4 p-3",
            div { class: "flex flex-col gap-1",
                p { class: "px-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                    "{translate(\"explorer-http-presets\")}"
                }
                for (method, url, headers, body) in HTTP_PRESETS {
                    {
                        let m = method.to_string();
                        let u = url.to_string();
                        let h = headers.to_string();
                        let b = body.to_string();
                        let short = url.strip_prefix("http://localhost:8080").unwrap_or(url);
                        let tone = MethodTone(method);
                        rsx! {
                            button {
                                key: "{method}-{url}",
                                r#type: "button",
                                class: "flex w-full cursor-pointer items-center gap-2 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-foreground/[0.05]",
                                onclick: move |_| {
                                    let _ = send(&HttpExplorerDraftRequest {
                                        method: m.clone(),
                                        url: u.clone(),
                                        headers_text: h.clone(),
                                        body: b.clone(),
                                    });
                                },
                                span { class: format!("w-10 shrink-0 rounded px-1 py-0.5 text-center font-mono text-[9px] font-semibold {tone}"),
                                    "{method}"
                                }
                                span { class: "min-w-0 flex-1 truncate font-mono text-[11px] text-foreground/85",
                                    "{short}"
                                }
                            }
                        }
                    }
                }
            }
            if !history.is_empty() {
                div { class: "flex flex-col gap-1",
                    p { class: "px-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                        "{translate(\"explorer-http-history\")}"
                    }
                    for (idx, row) in history.into_iter().enumerate() {
                        {
                            let m = row.method.clone();
                            let u = row.url.clone();
                            let tone = MethodTone(&row.method);
                            let short = row
                                .url
                                .split("://")
                                .nth(1)
                                .unwrap_or(&row.url)
                                .to_string();
                            rsx! {
                                button {
                                    key: "hist-{idx}",
                                    r#type: "button",
                                    class: "flex w-full cursor-pointer items-center gap-1.5 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-foreground/[0.05]",
                                    onclick: move |_| {
                                        let _ = send(&HttpExplorerDraftRequest {
                                            method: m.clone(),
                                            url: u.clone(),
                                            headers_text: DEFAULT_HTTP_HEADERS.to_string(),
                                            body: String::new(),
                                        });
                                    },
                                    span { class: format!("w-9 shrink-0 rounded px-1 py-0.5 text-center font-mono text-[9px] font-semibold {tone}"),
                                        "{row.method}"
                                    }
                                    span { class: "min-w-0 flex-1 truncate font-mono text-[10px] text-muted-foreground",
                                        "{short}"
                                    }
                                    if let Some(code) = row.status_code {
                                        span { class: format!("shrink-0 rounded px-1 py-px font-mono text-[9px] font-semibold {}", StatusTone(code)),
                                            "{code}"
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
