use dioxus::prelude::*;

use crate::Route;
use crate::site::{GITHUB_URL, SiteFooter, SiteNav};

#[component]
pub fn Privacy() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main { class: "mx-auto max-w-3xl px-6 py-16 sm:py-24",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "Legal · Effective December 2026"
                }
                h1 { class: "mt-3 font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                    "Privacy Policy"
                }
                p { class: "mt-4 text-base leading-relaxed text-text-muted",
                    "Vmux is built to run locally on your own hardware. This policy explains what stays on your devices, what minimal metadata our relay observes when you enable Remote Access, and how we handle your data across Vmux Desktop, the Vmux iOS companion app, and vmux.ai."
                }

                div { class: "mt-12 space-y-10 border-t border-border pt-10 text-sm leading-relaxed text-text-muted",
                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "1. Local-first by default"
                        }
                        p { class: "mt-3",
                            "Your browsing sessions, bookmarks, Knowledge notes, terminal output, source code, and conversation history are stored locally on your Mac. Vmux does not upload your workspace files, browser history, or chat transcripts to Vmux servers."
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "2. Remote Access & Encrypted QUIC Relay"
                        }
                        p { class: "mt-3",
                            "When you explicitly enable Remote Access to pair your iPhone companion with your Mac, traffic is routed through our QUIC relay (relay.vmux.ai) using an end-to-end encrypted inner QUIC session established directly between your paired devices."
                        }
                        ul { class: "mt-3 list-disc space-y-2 pl-5",
                            li {
                                strong { class: "text-text", "End-to-end encrypted payloads: " }
                                "The relay forwards encrypted packets between your Mac and paired iOS device and holds no cryptographic keys for the inner session. Conversation content, terminal output, and workspace data are opaque to the relay."
                            }
                            li {
                                strong { class: "text-text", "Zero content persistence: " }
                                "The relay maintains no database of messages or sessions. In-memory connection registrations are dropped immediately when a device disconnects. No conversation content is ever logged or stored."
                            }
                            li {
                                strong { class: "text-text", "Operational metadata observed: " }
                                "To route packets and enforce concurrent device limits, the relay transiently observes network metadata: connecting IP addresses, paired device and host identifiers, and connection timing (connect/disconnect timestamps). This metadata is used strictly for routing, abuse prevention, and service reliability."
                            }
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "3. Optional Account & Profile Metadata Sync"
                        }
                        p { class: "mt-3",
                            "Signing in to an optional Vmux account does not automatically upload workspace data. If you explicitly enable Profile synchronization, Vmux stores only the Profile name and identifier needed to synchronize profile identity across your devices. Browser data, local files, credentials, and running Sessions remain strictly local."
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "4. Third-party AI Agents & Websites"
                        }
                        p { class: "mt-3",
                            "Vmux lets you connect external ACP agents (such as Claude, Codex, Gemini, or local models) and visit websites in Chromium. Prompts sent to third-party AI providers and traffic sent to external websites travel directly from your device under those services' own privacy policies. Vmux does not proxy, inspect, or collect your third-party API keys or prompts."
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "5. Data Retention & Deletion"
                        }
                        ul { class: "mt-3 list-disc space-y-2 pl-5",
                            li {
                                strong { class: "text-text", "Conversation & workspace content: " }
                                "Stored locally only (0 days on Vmux servers)."
                            }
                            li {
                                strong { class: "text-text", "Relay routing state: " }
                                "Held in memory only for the duration of an active connection and discarded immediately upon disconnect."
                            }
                            li {
                                strong { class: "text-text", "Revoking access: " }
                                "You can revoke any paired iOS device or disable Remote Access at any time from Vmux Desktop settings, or delete local data directly from your device."
                            }
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "6. App Store Privacy Summary"
                        }
                        div { class: "mt-4 overflow-hidden rounded-xl border border-border",
                            table { class: "w-full border-collapse text-left text-xs",
                                thead { class: "border-b border-border bg-surface/60 text-text",
                                    tr {
                                        th { class: "px-4 py-2.5 font-medium", "Category" }
                                        th { class: "px-4 py-2.5 font-medium", "Collected?" }
                                        th { class: "px-4 py-2.5 font-medium", "Purpose & Linking" }
                                    }
                                }
                                tbody { class: "divide-y divide-border",
                                    tr {
                                        td { class: "px-4 py-2.5 text-text", "Conversation & workspace content" }
                                        td { class: "px-4 py-2.5", "No" }
                                        td { class: "px-4 py-2.5", "Local only; end-to-end encrypted over QUIC relay." }
                                    }
                                    tr {
                                        td { class: "px-4 py-2.5 text-text", "Device ID & connection metadata" }
                                        td { class: "px-4 py-2.5", "App functionality only" }
                                        td { class: "px-4 py-2.5", "Transient relay routing when Remote Access is enabled; not used for tracking or advertising." }
                                    }
                                    tr {
                                        td { class: "px-4 py-2.5 text-text", "Tracking / third-party ads" }
                                        td { class: "px-4 py-2.5", "No" }
                                        td { class: "px-4 py-2.5", "Vmux contains no ad SDKs or cross-app tracking." }
                                    }
                                }
                            }
                        }
                    }

                    section {
                        h2 { class: "text-xl font-semibold tracking-tight text-text",
                            "7. Contact"
                        }
                        p { class: "mt-3",
                            "Questions about this privacy policy or data requests can be submitted via our "
                            Link { class: "text-link no-underline hover:text-link-hover", to: Route::SupportPage {}, "Support page" }
                            " or by opening an issue on "
                            a {
                                class: "text-link no-underline hover:text-link-hover",
                                href: GITHUB_URL,
                                target: "_blank",
                                rel: "noopener noreferrer",
                                "GitHub"
                            }
                            "."
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
pub fn Support() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main { class: "mx-auto max-w-3xl px-6 py-16 sm:py-24",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "Help & Contact"
                }
                h1 { class: "mt-3 font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                    "Vmux Support"
                }
                p { class: "mt-4 text-base leading-relaxed text-text-muted",
                    "Need help pairing the iOS companion app, setting up an ACP agent, or reporting a bug in Vmux Desktop? Reach us through any of the channels below."
                }

                div { class: "mt-10 grid gap-4 sm:grid-cols-2",
                    a {
                        class: "action-spring flex flex-col justify-between rounded-xl border border-border bg-surface/60 p-5 no-underline hover:border-border-strong hover:bg-surface",
                        href: "https://github.com/vmux-ai/vmux/issues/new",
                        target: "_blank",
                        rel: "noopener noreferrer",
                        div {
                            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Bugs & Feature Requests" }
                            h2 { class: "mt-2 text-base font-semibold text-text", "Open a GitHub Issue" }
                            p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                                "Report crashes, pairing issues, or UI bugs directly to the maintainers with reproduction steps."
                            }
                        }
                        span { class: "mt-4 text-xs font-medium text-link", "github.com/vmux-ai/vmux/issues →" }
                    }

                    a {
                        class: "action-spring flex flex-col justify-between rounded-xl border border-border bg-surface/60 p-5 no-underline hover:border-border-strong hover:bg-surface",
                        href: "https://github.com/vmux-ai/vmux/security/advisories/new",
                        target: "_blank",
                        rel: "noopener noreferrer",
                        div {
                            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Private Disclosure" }
                            h2 { class: "mt-2 text-base font-semibold text-text", "Report a Security Issue" }
                            p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                                "Privately report vulnerabilities affecting Vmux Desktop, the iOS companion, or the QUIC relay."
                            }
                        }
                        span { class: "mt-4 text-xs font-medium text-link", "Security advisories →" }
                    }
                }

                section { class: "mt-12 border-t border-border pt-10",
                    h2 { class: "text-xl font-semibold tracking-tight text-text",
                        "Quick guides & troubleshooting"
                    }
                    ul { class: "mt-4 space-y-3 text-sm",
                        li {
                            Link {
                                class: "text-link no-underline hover:text-link-hover",
                                to: Route::DocPage { slug: "getting-things-done".into() },
                                "Start with Vmux →"
                            }
                            span { class: "ml-2 text-text-muted", "First-run setup, layouts, and everyday workflows." }
                        }
                        li {
                            Link {
                                class: "text-link no-underline hover:text-link-hover",
                                to: Route::DocPage { slug: "remote".into() },
                                "Remote access & iOS companion →"
                            }
                            span { class: "ml-2 text-text-muted", "Pairing your iPhone with QR codes and revoking devices." }
                        }
                        li {
                            Link {
                                class: "text-link no-underline hover:text-link-hover",
                                to: Route::DocPage { slug: "agents".into() },
                                "ACP agents & approvals →"
                            }
                            span { class: "ml-2 text-text-muted", "Connecting Claude, Codex, Gemini, or custom ACP agents." }
                        }
                        li {
                            Link {
                                class: "text-link no-underline hover:text-link-hover",
                                to: Route::PrivacyPage {},
                                "Privacy Policy →"
                            }
                            span { class: "ml-2 text-text-muted", "How local storage and the encrypted QUIC relay handle data." }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}
